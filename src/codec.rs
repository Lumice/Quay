use aes::{
    cipher::{block_padding::Pkcs7, BlockDecrypt, BlockDecryptMut, KeyInit, KeyIvInit},
    Aes256,
};
use anyhow::{bail, ensure, Result};
use sha1::{Digest, Sha1};
use std::io::{Cursor, Read};
pub type Key = [u8; 32];
pub const LIMIT: usize = 8 << 20;

pub fn decrypt<'a>(key: &Key, buf: &'a mut [u8]) -> Result<&'a [u8]> {
    ensure!(
        buf.len() >= 32 && buf.len().is_multiple_of(16),
        "Invalid encrypted block length"
    );
    let (iv, body) = buf.split_at_mut(16);
    Aes256::new(key.into()).decrypt_block(iv.into());
    cbc::Decryptor::<Aes256>::new(key.into(), (&*iv).into())
        .decrypt_padded_mut::<Pkcs7>(body)
        .map_err(|_| anyhow::anyhow!("Incorrect key or padding"))
}
pub fn adler(data: &[u8]) -> u32 {
    let mut a = simd_adler32::Adler32::from_checksum(0);
    a.write(data);
    a.finish()
}
pub fn sha(data: &[u8]) -> [u8; 20] {
    Sha1::digest(data).into()
}
pub fn expand(data: &[u8], size: usize, out: &mut Vec<u8>) -> Result<()> {
    ensure!(size <= LIMIT, "Chunk too large");
    out.clear();
    if data.starts_with(b"VSZa") && data.len() > 23 {
        out.resize(size, 0);
        let count =
            zstd::bulk::decompress_to_buffer(&data[8..data.len() - 15], out.as_mut_slice())?;
        ensure!(count == size, "Wrong Zstd length");
    } else if data.starts_with(b"VZa") && data.len() > 22 {
        // Supply the raw LZMA1 stream with an LZMA-alone header. Steam omits EOS.
        let mut header = [0; 13];
        header[..5].copy_from_slice(&data[7..12]);
        header[5..].copy_from_slice(&u64::MAX.to_le_bytes());
        out.reserve(size);
        let input = header.as_slice().chain(&data[12..data.len() - 10]);
        let stream = xz2::stream::Stream::new_lzma_decoder(64 << 20)?;
        xz2::read::XzDecoder::new_stream(input, stream)
            .take(size as u64)
            .read_to_end(out)?;
    } else if data.starts_with(b"PK") {
        let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
        ensure!(zip.len() == 1, "Expected a single ZIP entry");
        zip.by_index(0)?.take(size as u64 + 1).read_to_end(out)?;
    } else {
        bail!("Unknown chunk encoding")
    }
    ensure!(out.len() == size, "Wrong expanded length");
    Ok(())
}

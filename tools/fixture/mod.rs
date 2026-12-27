use aes::{
    cipher::{block_padding::Pkcs7, BlockEncrypt, BlockEncryptMut, KeyInit, KeyIvInit},
    Aes256,
};
use depot_workbench::{
    archive::{Chunk, File},
    codec::*,
    engine::Item,
};
use std::{
    collections::HashMap,
    io::{Cursor, Write},
    sync::Arc,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};
pub const KEY: Key = [17; 32];
pub fn encrypt(data: &[u8]) -> Vec<u8> {
    let iv = [42; 16];
    let mut prefix = iv.into();
    Aes256::new((&KEY).into()).encrypt_block(&mut prefix);
    let mut result = prefix.to_vec();
    result.extend(
        cbc::Encryptor::<Aes256>::new((&KEY).into(), &iv.into())
            .encrypt_padded_vec_mut::<Pkcs7>(data),
    );
    result
}
pub fn encode(kind: &str, data: &[u8]) -> Vec<u8> {
    let mut body = vec![];
    match kind {
        "zstd" => {
            body.extend(b"VSZa0000");
            body.extend(zstd::bulk::compress(data, 1).unwrap());
            body.extend([0; 15]);
        }
        "lzma" => {
            let stream = xz2::stream::Stream::new_lzma_encoder(
                &xz2::stream::LzmaOptions::new_preset(1).unwrap(),
            )
            .unwrap();
            let mut enc = xz2::write::XzEncoder::new_stream(Vec::new(), stream);
            enc.write_all(data).unwrap();
            let bytes = enc.finish().unwrap();
            body.extend(b"VZa0000");
            body.extend(&bytes[..5]);
            body.extend(&bytes[13..]);
            body.extend([0; 10]);
        }
        "zip" => {
            let mut writer = zip::ZipWriter::new(Cursor::new(&mut body));
            writer
                .start_file("data", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
            writer.finish().unwrap();
        }
        _ => panic!("Use zstd, lzma or zip"),
    }
    encrypt(&body)
}
pub type Store = HashMap<String, Vec<u8>>;
pub fn chunk(data: &[u8], kind: &str, offset: u64, store: &mut Store) -> Chunk {
    let body = encode(kind, data);
    let hash = sha(data);
    let packed = body.len() as u32;
    store.insert(hex::encode(hash), body);
    Chunk {
        id: hash.to_vec(),
        size: data.len() as u32,
        packed,
        sum: adler(data),
        offset,
    }
}
pub fn item(index: usize, data: &[u8], chunks: Vec<Chunk>) -> Item {
    Item {
        depot: 1,
        index,
        key: Some(KEY),
        file: File {
            path: format!("part{index}"),
            hash: sha(data).to_vec(),
            size: data.len() as u64,
            chunks,
            ..Default::default()
        },
    }
}
pub async fn server(store: Store, status: u16) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let store = Arc::new(store);
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let store = store.clone();
            tokio::spawn(async move {
                socket.set_nodelay(true).unwrap();
                let mut io = BufReader::new(socket);
                let mut line = String::new();
                loop {
                    line.clear();
                    if !matches!(io.read_line(&mut line).await,Ok(n) if n>0) {
                        break;
                    }
                    let Some(key) = line
                        .split_whitespace()
                        .nth(1)
                        .and_then(|s| s.strip_prefix("/depot/1/chunk/"))
                    else {
                        break;
                    };
                    let data = store.get(key);
                    loop {
                        line.clear();
                        if !matches!(io.read_line(&mut line).await,Ok(n) if n>0) {
                            return;
                        }
                        if line == "\r\n" {
                            break;
                        }
                    }
                    let code = if data.is_some() { 200 } else { status };
                    let bytes = data.map_or(&[][..], |s| &s[..]);
                    if io
                        .write_all(
                            format!(
                                "HTTP/1.1 {code} Response\r\nContent-Length: {}\r\n\r\n",
                                bytes.len()
                            )
                            .as_bytes(),
                        )
                        .await
                        .is_err()
                        || io.write_all(bytes).await.is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    addr
}

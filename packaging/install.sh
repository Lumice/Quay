#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
data=${XDG_DATA_HOME:-"$HOME/.local/share"}
dest=$data/quay
mkdir -p "$dest" "$data/applications"
install -m755 quay "$dest/quay"
install -m644 LICENSE NOTICE.txt update.pub Inter-LICENSE Lucide-LICENSE "$dest/"
cp -R icons "$data/"
python3 - "$dest/quay" "$data/applications/quay.desktop" <<'PY'
from pathlib import Path
import sys
exe = sys.argv[1].replace('\\','\\\\\\\\').replace('"','\\\\"').replace('%','%%').replace('$','\\\\$').replace(chr(96),'\\\\'+chr(96))
Path(sys.argv[2]).write_text(Path('quay.desktop').read_text().replace('Exec=quay ',f'Exec="{exe}" '))
PY

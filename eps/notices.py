"""package the notices from the exact pscat release used by the plugin."""

import json
from pathlib import Path
from subprocess import check_output

metadata = json.loads(check_output([
    "cargo", "metadata", "--locked", "--format-version", "1",
    "--filter-platform", "wasm32-unknown-unknown",
]))
crate, = (p for p in metadata["packages"] if p["name"] == "pscat")
root = Path(crate["manifest_path"]).parent
files = [
    "LICENSE-MIT", "THIRD_PARTY_NOTICES.md", "LICENSE-OFL", "fonts/LICENSE",
    "fonts/base35/URW-symbols/LICENSE.OFL", "fonts/base35/URW-symbols/LICENSE.md",
    "fonts/emoji/LICENSE.md", "fonts/emoji/PROVENANCE.md",
]
files.extend(sorted(str(p.relative_to(root)) for p in root.glob("fonts/base35/*/GUST-FONT-LICENSE.txt")))
notices = [f"pscat {crate['version']} ({crate['repository']})"]
for file in files:
    notices.append(f"--- {file} ---\n\n{(root / file).read_text()}")
Path("pscat.LICENSE").write_text("\n\n".join(notices))

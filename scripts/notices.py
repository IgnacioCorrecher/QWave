"""Collect release dependency notices from the exact Cargo.lock sources."""
import json
from pathlib import Path
import subprocess

metadata = json.loads(subprocess.check_output([
    "cargo", "metadata", "--locked", "--format-version", "1",
    "--filter-platform", "aarch64-apple-darwin",
]))
texts = {}
print("QWave — third-party software\n")
print("Unmodified Rust dependency sources, including MPL-covered files,")
print("are available at the version-specific links below.\n")
for package in metadata["packages"]:
    if package["id"] == metadata["resolve"]["root"]:
        continue
    name = package["name"]
    version = package["version"]
    license_id = package["license"]
    directory = Path(package["manifest_path"]).parent
    files = sorted(path for path in directory.iterdir() if path.is_file()
                   and path.name.lower().startswith(("license", "licence", "notice", "copying", "copyright")))
    notices = [path.read_text().strip() for path in files]
    # Some crates reference a workspace license omitted from their archive.
    if not notices:
        if "MIT" not in license_id:
            raise ValueError(f"Missing license for {name} {version}")
        notices = [Path("LICENSE").read_text().split("\n\n", 2)[2].strip()]
    references = [str(texts.setdefault(text, len(texts) + 1)) for text in notices]
    print(f"{name} {version} — {license_id} — notices {', '.join(references)}")
    if package["authors"]:
        print("Authors:", ", ".join(package["authors"]))
    print(f"https://crates.io/api/v1/crates/{name}/{version}/download\n")
for text, number in texts.items():
    print(f"\n===== Notice {number} =====\n\n{text}")
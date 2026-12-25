"""Rebuild the offline Windows dependency index using the selected Cargo graph."""
import argparse
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-pc-windows-msvc"
OUT = ROOT / "THIRD_PARTY_LICENSES.txt"


def cargo(*args):
    # CI forces color for human-readable logs. Escape sequences in cargo tree
    # would turn the same package into multiple distinct lookup keys.
    return subprocess.check_output(
        ["cargo", *args, "--locked", "--color", "never"], cwd=ROOT, encoding="utf-8"
    )


def read(path):
    raw = path.read_text(encoding="utf-8-sig").strip("\n")
    return "\n".join(line.rstrip(" \t") for line in raw.split("\n"))


def collect():
    metadata = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", TARGET))
    tree = cargo("tree", "--target", TARGET, "--edges", "normal,build",
                 "--prefix", "none", "--format", "{p}")
    selected = {line.split(" (")[0] for line in tree.splitlines()}
    packages = [p for p in metadata["packages"] if f"{p['name']} v{p['version']}" in selected]
    if len(packages) != len(selected):
        raise ValueError("Cargo tree and metadata disagree")
    roots = {p["name"]: Path(p["manifest_path"]).parent for p in packages}
    apache = roots["dirs"] / "LICENSE-APACHE"
    extra = ROOT / "licenses"
    # Some crates omit notices that only exist at the repository root.
    overrides = {
        "rust-i18n-macro": roots["rust-i18n"] / "LICENSE",
        "rust-i18n-support": roots["rust-i18n"] / "LICENSE",
        "taffy": extra / "taffy.txt",
        "seahash": extra / "seahash.txt",
        **{name: extra / "webview2-rs.txt" for name in
           ("webview2-com", "webview2-com-sys", "webview2-com-macros")},
    }
    texts, index = {}, []
    for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
        if p["id"] == metadata["resolve"]["root"]:
            continue
        name, version, license_id = p["name"], p["version"], p["license"]
        folder = Path(p["manifest_path"]).parent
        files = sorted(f for f in folder.iterdir() if f.is_file() and f.name.lower().startswith(
            ("license", "licence", "notice", "unlicense", "copying", "copyright")))
        if name in overrides:
            files.append(overrides[name])
        if name == "webview2-com-sys":
            # The MSVC build statically links the SDK loader supplied by this crate.
            files.append(extra / "Microsoft.Web.WebView2.txt")
        if "Apache-2.0" in license_id:
            files.append(apache)
        if not files:
            raise RuntimeError(f"Missing notices for {name} {version}")
        refs = []
        for f in files:
            text = read(f)
            if not text:
                raise ValueError(f"Empty notice for {name}")
            code = texts.setdefault(text, f"L{len(texts)+1:03}")
            if code not in refs:
                refs.append(code)
        index.append(f"{name} {version} | {license_id} | {', '.join(refs)}\n"
                     f"  https://crates.io/crates/{name}/{version}  {p['repository'] or ''}".rstrip())
    header = (f"DouyinDesk / {TARGET} / {len(index)} Rust packages\n"
              "Normal and build dependencies selected by Cargo.lock and cargo tree.\n"
              "Each row lists the upstream license expression and references to notices below.\n"
              "For alternatives (OR or legacy slash), the upstream alternatives are preserved.\n"
              "Shared texts are reproduced once. Component credits and other terms are in THIRD_PARTY_NOTICES.md.\n")
    return (header + "\n" + "\n".join(index) + "\n\n" +
            "\n\n".join(f"===== {code} =====\n{text}" for text, code in texts.items()) + "\n").encode()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare without writing")
    opts = parser.parse_args()
    document = collect()
    if opts.check:
        if OUT.read_bytes() != document:
            raise SystemExit("Run python tools/notices.py to update the checked-in notices.")
    else:
        OUT.write_bytes(document)
    print(document.splitlines()[0].decode())

"""Pack the release build for the system this runs on: python packaging/package.py

Leaves dist/<name>.zip (or .tar.gz) to download and dist/try/ with the same files unpacked, which
packaging/try.py starts. The licenses of everything built into the app go along with it.
"""

import json
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import zipfile
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DIST = ROOT / "dist"
LICENSE = re.compile(r"^(licen[sc]e|copying|copyright|notice|attribution|unlicense)", re.I)


# Files a program must not need to start: the Visual C++ redistributable and the printing parts that
# some Windows editions leave out.
NOT_EVERYWHERE = re.compile(r"^(vcruntime|msvcp|prntvpt|windows\.data\.pdf)", re.I)


def needed_at_start(exe):
    """The files Windows loads before an .exe runs, from the import table in its header."""
    u16 = lambda at: int.from_bytes(exe[at : at + 2], "little")
    u32 = lambda at: int.from_bytes(exe[at : at + 4], "little")
    pe = u32(0x3C)
    first_section = pe + 24 + u16(pe + 20)
    sections = [first_section + 40 * i for i in range(u16(pe + 6))]

    def in_file(address):
        s = next(s for s in sections if u32(s + 12) <= address < u32(s + 12) + u32(s + 16))
        return address - u32(s + 12) + u32(s + 20)

    # 64-bit programs only: the table's place is the second entry after a header of 112 bytes.
    at, names = in_file(u32(pe + 24 + 112 + 8)), []
    while u32(at + 12):
        name = in_file(u32(at + 12))
        names.append(exe[name : exe.index(0, name)].decode())
        at += 20
    return sorted(names, key=str.lower)


def output(*command):
    return subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout


def built_in(meta):
    """The packages that end up in the app: not those only used to build or test it."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    seen, todo = set(), [meta["resolve"]["root"]]
    while todo:
        here = todo.pop()
        if here in seen:
            continue
        seen.add(here)
        todo += [d["pkg"] for d in nodes[here]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    seen.discard(meta["resolve"]["root"])
    return [p for p in meta["packages"] if p["id"] in seen]


def license_files(package):
    here = Path(package["manifest_path"]).parent
    found = [f for f in here.iterdir() if f.is_file() and LICENSE.match(f.name)]
    if package["license_file"]:
        found.append(here / package["license_file"])
    # A crate from a repository of many: the repository's own files count for it too.
    root = next((d for d in [here, *here.parents] if (d / ".cargo-ok").exists()), here)
    if (package["source"] or "").startswith("git+"):
        found += [f for f in root.iterdir() if f.is_file() and LICENSE.match(f.name)]
        if (root / "licenses").is_dir():
            found += [f for f in (root / "licenses").rglob("*") if f.is_file()]
    return sorted({f.resolve() for f in found if f.exists()})


def write_licenses(to, meta):
    users, bare = defaultdict(set), []
    for p in built_in(meta):
        name = f"{p['name']} {p['version']}"
        files = license_files(p)
        for f in files:
            users[f.read_text("utf-8", "replace").strip()].add(name)
        if not files:
            bare.append(f"{name}: {p['license']}, {p['repository'] or 'no repository given'}")
    lines = ["This app contains the software below, under the licenses that follow each list.", ""]
    for text, names in sorted(users.items(), key=lambda u: (-len(u[1]), sorted(u[1]))):
        lines += ["=" * 100, "\n".join(sorted(names)), "-" * 100, text, ""]
    if bare:
        lines += ["=" * 100, "These name their license without including its text:", "", *sorted(bare)]
    to.write_text("\n".join(lines) + "\n", "utf-8")
    print(f"licenses: {len(users)} texts, {len(bare)} packages without one, {to.stat().st_size // 1024} KB")


def main():
    host = re.search(r"^host: (.+)$", output("rustc", "-vV"), re.M)[1]
    meta = json.loads(output("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", host))
    version = next(p["version"] for p in meta["packages"] if p["id"] == meta["resolve"]["root"])
    release = Path(meta["target_directory"]) / "release"
    system = platform.system()
    shutil.rmtree(DIST, ignore_errors=True)
    folder = DIST / "try" / "MyPaint"
    folder.mkdir(parents=True)

    if system == "Darwin":
        app = folder / "MyPaint.app" / "Contents"
        (app / "MacOS").mkdir(parents=True)
        shutil.copy2(release / "mypaint", app / "MacOS" / "mypaint")
        info = {
            "CFBundleName": "MyPaint",
            "CFBundleDisplayName": "MyPaint",
            "CFBundleIdentifier": "io.github.zkenda.mypaint",
            "CFBundleExecutable": "mypaint",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": version,
            "CFBundleVersion": version,
            "LSMinimumSystemVersion": "11.0",
            "NSHighResolutionCapable": True,
        }
        (app / "Info.plist").write_bytes(plistlib.dumps(info))
        # Signed by nobody in particular: Apple's processors refuse to run what is not signed at all.
        subprocess.run(["codesign", "--force", "--sign", "-", app.parent], check=True)
    else:
        exe = "mypaint.exe" if system == "Windows" else "mypaint"
        shutil.copy2(release / exe, folder / exe)
        if system == "Windows":
            needs = needed_at_start((folder / exe).read_bytes())
            print("needed to start:", " ".join(needs))
            if missing := [d for d in needs if NOT_EVERYWHERE.match(d)]:
                sys.exit(f"some PCs lack {missing}: see build.rs and .cargo/config.toml")
    for f in ["README.md", "NOTICE.md"]:
        text = (ROOT / f).read_text("utf-8")
        # The picture stays in the repository.
        (folder / f).write_text(re.sub(r"^!\[.*\]\(docs/.*\)\n\n", "", text, flags=re.M), "utf-8")
    shutil.copy2(ROOT / "assets/icons/LICENSE", folder / "LICENSE-icons.txt")
    write_licenses(folder / "LICENSES-of-others.txt", meta)

    if system == "Darwin":
        to = DIST / "MyPaint-macOS-Apple-silicon.zip"
        subprocess.run(["ditto", "-c", "-k", "--keepParent", folder, to], check=True)
    elif system == "Windows":
        to = DIST / "MyPaint-Windows.zip"
        with zipfile.ZipFile(to, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for f in sorted(folder.rglob("*")):
                z.write(f, f.relative_to(folder.parent))
    else:
        to = DIST / "MyPaint-Linux.tar.gz"
        with tarfile.open(to, "w:gz") as t:
            t.add(folder, folder.name)
    print(f"{to.name}: {to.stat().st_size / 1e6:.0f} MB")


if __name__ == "__main__":
    sys.exit(main())

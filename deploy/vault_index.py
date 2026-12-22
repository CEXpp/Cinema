"""Create local Jellyfin NFO sidecars without network requests or overwriting files."""
import argparse
import os
from pathlib import Path
import re
import xml.etree.ElementTree as ET

CODE = re.compile(r"(?<![a-z0-9])([a-z]{2,10})[-_ ]?([0-9]{2,7})(?![a-z0-9])", re.I)
VIDEO = {".mp4", ".mov", ".mkv", ".webm", ".m4v", ".avi"}


def catalog(root, write=False, tags=(), category=None):
    root = root.resolve(strict=True)
    count = 0
    for p in root.rglob("*"):
        if p.suffix.lower() not in VIDEO or p.is_symlink() or not p.is_file():
            continue
        if p.resolve() != p or p.stat().st_nlink != 1 or any(
                s.startswith(".") for s in p.relative_to(root).parts):
            continue
        match = CODE.search(p.stem)
        target = p.with_suffix(".nfo")
        if not match or target.exists() or target.is_symlink():
            continue
        code = f"{match[1].upper()}-{match[2]}"
        doc = ET.Element("movie")
        name = (p.stem[:match.start()] + " " + p.stem[match.end():]).strip(" ._-[]")
        ET.SubElement(doc, "title").text = f"{code} {name}".strip()
        ET.SubElement(doc, "sorttitle").text = code
        ET.SubElement(doc, "originaltitle").text = code.replace("-", "")
        if category:
            ET.SubElement(doc, "genre").text = category
        for tag in dict.fromkeys(tags):
            ET.SubElement(doc, "tag").text = tag
        if write:
            with target.open("xb") as out:
                ET.ElementTree(doc).write(out, encoding="utf-8", xml_declaration=True)
        count += 1
    return count


if __name__ == "__main__":
    arg = argparse.ArgumentParser(description=__doc__)
    arg.add_argument("directory", type=Path)
    arg.add_argument("--write", action="store_true")
    arg.add_argument("--category")
    arg.add_argument("--tag", action="append", default=[])
    args = arg.parse_args()
    os.umask(0o027)
    print("Written" if args.write else "Eligible", catalog(args.directory, args.write, args.tag, args.category))

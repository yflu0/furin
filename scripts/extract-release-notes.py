"""Write release notes to stdout, or leave it empty for GitHub-generated notes."""
import argparse
import re
import subprocess
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


def changelog_entry(markdown, version):
    sections = re.split(r"^##[ \t]+([^\n]*)$", markdown, flags=re.MULTILINE)
    number = re.escape(version)
    heading = re.compile(rf"(?:\[v?{number}\]|v?{number})(?:\s|$)")
    for title, body in zip(sections[1::2], sections[2::2]):
        if heading.match(title):
            return re.sub(r"<!--.*?-->", "", body, flags=re.DOTALL).strip()
    return ""


def previous_tag(tag):
    tags = subprocess.check_output(
        ["git", "tag", "--merged", tag, "--list", "v*"], cwd=ROOT, text=True
    ).splitlines()
    current = tuple(map(int, tag[1:].split(".")))
    earlier = []
    for candidate in tags:
        if re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", candidate):
            version = tuple(map(int, candidate[1:].split(".")))
            if version < current:
                earlier.append((version, candidate))
    return max(earlier)[1] if earlier else None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("checksum", type=Path, help="Final DMG .sha256 file")
    parser.add_argument("repository_url")
    args = parser.parse_args()

    version = args.tag.removeprefix("v")
    changelog = ROOT / "CHANGELOG.md"
    body = changelog_entry(changelog.read_text(encoding="utf-8"), version) if changelog.exists() else ""
    if not body:
        return

    dmg = f"Furin-{version}-arm64.dmg"
    checksum = args.checksum.read_text(encoding="utf-8").strip()
    if not re.fullmatch(rf"[0-9a-f]{{64}}  {re.escape(dmg)}", checksum):
        raise SystemExit(f"Expected a SHA-256 checksum for {dmg}")

    print(body)
    print(f"""
### Install on Apple Silicon

Download `{dmg}` and `{dmg}.sha256` to the same folder. Run this command there to verify the checksum and open the image.

```sh
shasum -a 256 -c {dmg}.sha256 && open {dmg}
```

Drag `Furin.app` to Applications, then eject the image. Requires macOS 14 or later.

**SHA-256** `{checksum.split()[0]}`""")
    previous = previous_tag(args.tag)
    if previous:
        print(f"\n[Full Changelog]({args.repository_url}/compare/{previous}...{args.tag})")


if __name__ == "__main__":
    main()

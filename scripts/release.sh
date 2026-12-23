#!/usr/bin/env bash
# Bumps the version, commits "Jellybean X.Y.Z" and tags vX.Y.Z. Does not push.
# Writes draft release notes to NOTES_FILE for `gh release create -F`.
# Usage: scripts/release.sh patch|minor|major|X.Y.Z NOTES_FILE
set -euo pipefail
cd "$(dirname "$0")/.."

[ $# = 2 ] || { echo "usage: $0 patch|minor|major|X.Y.Z NOTES_FILE" >&2; exit 2; }
git diff --quiet && git diff --cached --quiet || { echo "working tree is dirty" >&2; exit 1; }

old=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
IFS=. read -r major minor patch <<<"$old"
case $1 in
  major) new="$((major + 1)).0.0" ;;
  minor) new="$major.$((minor + 1)).0" ;;
  patch) new="$major.$minor.$((patch + 1))" ;;
  [0-9]*.[0-9]*.[0-9]*) new=$1 ;;
  *) echo "bad level: $1" >&2; exit 2 ;;
esac
git rev-parse -q --verify "refs/tags/v$new" >/dev/null && { echo "v$new already exists" >&2; exit 1; }
prev=$(git describe --tags --abbrev=0 --match 'v[0-9]*' --exclude 'v*-*' 2>/dev/null || true)
date=$(date +%F)
ids=$(scripts/release-check.sh | tail -n +2 | grep -E '^[A-Z]+-[0-9]+ is now ' | cut -d' ' -f1 || true)

sed -i "0,/^version = \"$old\"/s//version = \"$new\"/" Cargo.toml
sed -i "/^name = \"jellybean\"$/{n;s/^version = \"$old\"/version = \"$new\"/}" Cargo.lock
sed -i "s|^\(    \)<release version=\"$old\"|\1<release version=\"$new\" date=\"$date\"/>\n&|" data/io.github.DisposableSoftware.Jellybean.metainfo.xml
sed -i "s|^\.TH JELLYBEAN 1 [0-9-]* \"jellybean $old\"|.TH JELLYBEAN 1 $date \"jellybean $new\"|" data/jellybean.1

nix develop -c cargo test --quiet >/dev/null 2>&1 || { git checkout -- .; echo "cargo test failed; version left at $old" >&2; exit 1; }

git commit -q -am "Jellybean $new" -m "Spec: INT-31, INT-32, INT-41"
git tag -a "v$new" -m "Jellybean $new"

changes=$(
  if [ -n "$prev" ]; then
    for id in $ids; do
      row=$(grep -h "^| \`$id\` | " spec/[!R]*.md | head -1 | awk -F' [|] ' '{print $2}')
      echo "- \`$id\`: $row"
    done
    git log --format='- %s' "$prev..v$new^" | grep -v -e '^- spec: ' -e '^- Jellybean '
  else
    echo "- First release."
  fi
)
cat >"$2" <<NOTES
> [!WARNING]
> **Certified, artisanal, vibe-coded slop.** An AI wrote all of it while a person said "yeah, looks good" and pressed Enter a lot.

## Changes

$changes

## Install

On SteamOS, in Desktop Mode, leave Steam open (the controller only works as a mouse and keyboard while it runs), open Konsole and run:

\`\`\`sh
curl -fsSL https://github.com/DisposableSoftware/jellybean/releases/latest/download/install-steamos.sh | bash
\`\`\`

It installs the latest AppImage as \`~/Applications/Jellybean.AppImage\` (checked against \`SHA256SUMS\`), adds a desktop entry, adds Jellybean to Steam with its artwork, and puts the Steam Input layout where Steam lists it. Steam closes for a few seconds while the shortcut is added and starts again by itself (5 second countdown first, Ctrl+C cancels; \`--no-steam-restart\` stops with instructions instead). Read [the script](https://github.com/DisposableSoftware/jellybean/blob/v$new/scripts/install-steamos.sh) before you run it. To install exactly this version, run this release's copy: \`curl -fsSL https://github.com/DisposableSoftware/jellybean/releases/download/v$new/install-steamos.sh | bash\`. To remove it again, add \`-s -- --uninstall\` after \`bash\`.

Then pick the layout once: in Steam, open Jellybean's Controller settings, choose Templates, and select Jellybean. It maps the D-pad, A, B, X, Y, Start and the shoulder buttons to the keys the app listens for.

On any other x86_64 Linux, download \`Jellybean-$new-x86_64.AppImage\` from this release, check it with \`sha256sum -c --ignore-missing SHA256SUMS\`, make it executable and add it to Steam as a non-Steam game. With Nix:

\`\`\`sh
nix run github:DisposableSoftware/jellybean/v$new#jellybean-gl
\`\`\`

See the [README](https://github.com/DisposableSoftware/jellybean/blob/v$new/README.md).
NOTES
echo "v$new"

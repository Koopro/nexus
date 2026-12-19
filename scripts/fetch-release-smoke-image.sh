#!/usr/bin/env bash
# Obtain the official disposable Ubuntu guest image. Verify its signed checksum list.
set -euo pipefail
out="${1:?output directory required}"
mkdir -p "$out"
cd "$out"
base=https://cloud-images.ubuntu.com/releases/noble/release
image=ubuntu-24.04-server-cloudimg-amd64.img
# Ubuntu Cloud Image Builder (the pinned fingerprint is the trust root, not the keyserver).
fingerprint=D2EB44626FDDC30B513D5BB71A5D6C4C7DB87C81
homedir="$(mktemp -d)"
trap 'rm -rf "$homedir"' EXIT
curl --fail --silent --show-error --location --retry 2 --max-time 60 \
  "https://keyserver.ubuntu.com/pks/lookup?op=get&search=0x$fingerprint" -o "$homedir/key"
# Decode the key without contacting a local gpg-agent. Verify the pinned signing
# fingerprint in the cryptographic result, even if a keyserver sends extra keys.
gpg --batch --no-autostart --homedir "$homedir" --dearmor < "$homedir/key" > "$homedir/ubuntu.gpg"
test -s "$homedir/ubuntu.gpg"
for name in SHA256SUMS SHA256SUMS.gpg; do
  curl --fail --silent --show-error --location --retry 2 --max-time 60 "$base/$name" -o "$name"
done
gpgv --status-fd 1 --keyring "$homedir/ubuntu.gpg" SHA256SUMS.gpg SHA256SUMS |
  awk -v expected="$fingerprint" '$2 == "VALIDSIG" && $3 == expected { found = 1 } END { exit !found }'
grep -E "[[:space:]]\\*?${image//./\\.}$" SHA256SUMS > image.sha256
test "$(wc -l < image.sha256)" = 1
if [ ! -f "$image" ] || ! sha256sum -c --status image.sha256; then
  curl --fail --silent --show-error --location --retry 2 --max-time 450 "$base/$image" -o "$image.part"
  mv "$image.part" "$image"
fi
sha256sum -c image.sha256

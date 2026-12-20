#!/bin/sh
# Builds the signed apt source from a folder with .deb files.
# Usage: build.sh FOLDER_WITH_PACKAGES OUTPUT_FOLDER ADDRESS KEY
set -eu

packages=$1 output=$2 address=$3 key=$4

[ ! -e "$output" ] || { echo "$output exists already" >&2; exit 1; }
mkdir -p "$output/pool" "$output/dists/stable"
cp "$packages"/*.deb "$output/pool/"

cd "$output"
for architecture in amd64 arm64; do
  folder=dists/stable/main/binary-$architecture
  mkdir -p "$folder"
  apt-ftparchive --arch "$architecture" packages pool > "$folder/Packages"
  [ -s "$folder/Packages" ] || { echo "there is no package for $architecture" >&2; exit 1; }
  gzip -9nk "$folder/Packages"
done

apt-ftparchive \
  -o APT::FTPArchive::Release::Origin=mekkyz \
  -o APT::FTPArchive::Release::Label=mekkyz \
  -o APT::FTPArchive::Release::Suite=stable \
  -o APT::FTPArchive::Release::Codename=stable \
  -o APT::FTPArchive::Release::Architectures="amd64 arm64" \
  -o APT::FTPArchive::Release::Components=main \
  -o APT::FTPArchive::Release::Acquire-By-Hash=no \
  release dists/stable > Release
mv Release dists/stable/Release

sign() { gpg --batch --yes --local-user "$key" --digest-algo SHA512 "$@"; }
sign --clearsign --output dists/stable/InRelease dists/stable/Release
sign --armor --detach-sign --output dists/stable/Release.gpg dists/stable/Release

# One file with the address and the key: nothing else is needed on the computer of the user.
gpg --batch --armor --export-options export-minimal --export "$key" > key.asc
{
  printf 'Types: deb\nURIs: %s\nSuites: stable\nComponents: main\nArchitectures: amd64 arm64\nSigned-By:\n' "$address"
  sed -e 's/^$/./' -e 's/^/ /' key.asc
} > mekkyz.sources

cat > index.html <<PAGE
<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>Packages for Debian and Ubuntu</title>
<h1>Packages for Debian and Ubuntu</h1>
<pre>sudo curl -fsSLo /etc/apt/sources.list.d/mekkyz.sources $address/mekkyz.sources
sudo apt update
sudo apt install ymlio</pre>
</html>
PAGE

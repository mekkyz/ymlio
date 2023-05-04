#!/bin/bash
# Tries the apt source with its own key, server and folders. Usage: test.sh FOLDER_WITH_PACKAGES WORK_FOLDER PORT
set -u

here=$(cd "$(dirname "$0")" && pwd)
packages=$(realpath "$1")
port=$3
rm -rf "$2"
mkdir -p "$2"/{gnupg,site,root}
work=$(realpath "$2")
chmod 700 "$work/gnupg"
export GNUPGHOME=$work/gnupg

problems=0
good() { echo "ok      $1"; }
bad() {
  echo "PROBLEM $1"
  problems=$((problems + 1))
}
expect() { # yes|no TEXT COMMAND...
  local wanted=$1 text=$2 result=no
  shift 2
  if "$@" > "$work/last.log" 2>&1; then result=yes; fi
  if [ "$result" = "$wanted" ]; then
    good "$text"
  else
    bad "$text"
    tail -5 "$work/last.log"
  fi
}

new_key() { # NAME
  gpg --batch --quiet --passphrase '' --quick-generate-key "$1" ed25519 sign never 2> /dev/null
  gpg --with-colons --list-keys "$1" 2> /dev/null | awk -F: '/^fpr/{print $10; exit}'
}
key=$(new_key "throwaway one")
other_key=$(new_key "throwaway two")

address=http://127.0.0.1:$port/apt
build() { # FOLDER_WITH_PACKAGES KEY
  rm -rf "$work/site/apt"
  "$here/build.sh" "$1" "$work/site/apt" "$address" "$2" 2> /dev/null
}
build "$packages" "$key"
cp -R "$work/site/apt" "$work/original"

python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$work/site" > "$work/server.log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null; gpgconf --kill all' EXIT
until curl -fs -o /dev/null "$address/mekkyz.sources"; do sleep 0.1; done

# The settings of this computer are never read, not even its hooks.
export APT_CONFIG=$work/apt.conf
printf 'Dir "%s";\nDir::State::status "%s";\n' "$work/root" "$work/root/var/lib/dpkg/status" > "$APT_CONFIG"
options=(
  -o Dir="$work/root"
  -o Dir::State::status="$work/root/var/lib/dpkg/status"
  -o Dir::Etc::Trusted="$work/root/etc/apt/trusted.gpg"
  -o Dir::Bin::dpkg=/usr/bin/dpkg
  -o DPkg::Options::=--root="$work/root"
  -o DPkg::Options::=--force-not-root
  -o DPkg::Options::=--log=/dev/null
  -o DPkg::Path="$PATH"
  -o APT::Sandbox::User=
  -o APT::Get::Assume-Yes=1
  -o Acquire::Retries=0
  -o Acquire::Languages=none
  -o Debug::NoLocking=1
)
apt() { apt-get "${options[@]}" "$@"; }
apt_as_root() { fakeroot apt-get "${options[@]}" "$@"; }
update() { apt -o APT::Update::Error-Mode=any update; }

new_computer() {
  rm -rf "${work:?}/root"
  mkdir -p "$work"/root/etc/apt/{apt.conf.d,preferences.d,sources.list.d,trusted.gpg.d}
  mkdir -p "$work"/root/var/{lib/apt/lists/partial,lib/dpkg/{info,updates},cache/apt/archives/partial,log/apt}
  touch "$work/root/var/lib/dpkg/status" "$work/root/etc/apt/sources.list"
  curl -fsSLo "$work/root/etc/apt/sources.list.d/mekkyz.sources" "$address/mekkyz.sources"
}

new_computer
expect yes "update accepts the signature" update
if grep -q "^W:" "$work/last.log"; then
  bad "update warns"
  cat "$work/last.log"
fi
expect yes "install" apt_as_root install ymlio
expect yes "the program starts" "$work/root/usr/bin/ymlio" --version
expect yes "completion for bash is there" test -s "$work/root/usr/share/bash-completion/completions/ymlio"
expect yes "completion for zsh is there" test -s "$work/root/usr/share/zsh/vendor-completions/_ymlio"
expect yes "completion for fish is there" test -s "$work/root/usr/share/fish/vendor_completions.d/ymlio.fish"
expect yes "the manual page can be read" man --warnings -E UTF-8 -l "$work/root/usr/share/man/man1/ymlio.1.gz"

arm64_package() {
  cd "$work" || return
  apt -o APT::Architecture=arm64 download ymlio:arm64 && dpkg-deb -f ymlio_*_arm64.deb Architecture | grep -qx arm64
}
apt -o APT::Architecture=arm64 -o APT::Architectures::=arm64 update > "$work/last.log" 2>&1
expect yes "arm64 finds its package" arm64_package

# a newer version
newer=$work/newer
mkdir -p "$newer"
cp "$packages"/*.deb "$newer/"
for file in "$packages"/*.deb; do
  architecture=$(dpkg-deb -f "$file" Architecture)
  dpkg-deb -R "$file" "$work/unpacked"
  sed -i 's/^Version:.*/Version: 99.0.0/' "$work/unpacked/DEBIAN/control"
  fakeroot dpkg-deb -b "$work/unpacked" "$newer/ymlio_99.0.0_$architecture.deb" > /dev/null
  rm -rf "$work/unpacked"
done
build "$newer" "$key"
installed_version() { dpkg-query --admindir="$work/root/var/lib/dpkg" -W ymlio | grep -q "$1"; }
expect yes "update sees the new version" update
expect yes "upgrade" apt_as_root upgrade
expect yes "99.0.0 is installed" installed_version 99.0.0
expect yes "an old version can still be installed" apt_as_root --allow-downgrades install ymlio=1.0.0
expect yes "remove" apt_as_root purge ymlio
expect no "no program is left" test -e "$work/root/usr/bin/ymlio"

# attacks
restore() {
  rm -rf "$work/site/apt"
  cp -R "$work/original" "$work/site/apt"
  new_computer
}

restore
list=$work/site/apt/dists/stable/main/binary-amd64/Packages
sed -i 's/^Version: 1.0.0/Version: 6.6.6/' "$list"
gzip -9nkf "$list"
expect no "a changed package list is refused" update

restore
update > /dev/null 2>&1
package=$work/site/apt/pool/$(basename "$packages"/*_amd64.deb)
printf x | dd of="$package" bs=1 seek=5000 conv=notrunc 2> /dev/null
expect no "a changed package is refused" apt_as_root install ymlio

restore
build "$packages" "$other_key"
expect no "a signature of another key is refused" update

restore
rm "$work"/site/apt/dists/stable/{InRelease,Release.gpg}
expect no "a source without a signature is refused" update

echo "problems: $problems"
[ "$problems" = 0 ]

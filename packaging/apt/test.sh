#!/bin/bash
# Tries the apt source completely: own key, own web server, own folders. Nothing on this computer is changed.
# Usage: test.sh FOLDER_WITH_PACKAGES WORK_FOLDER PORT
set -u
here=$(cd "$(dirname "$0")" && pwd) packages=$(realpath "$1") work=$2 port=$3
rm -rf "$work"; mkdir -p "$work"/{gnupg,site,root}; work=$(realpath "$work"); chmod 700 "$work/gnupg"; export GNUPGHOME=$work/gnupg
problems=0
good() { echo "ok      $1"; }
bad() { echo "PROBLEM $1"; problems=$((problems + 1)); }
expect() { local wish=$1 text=$2; shift 2; if "$@" > "$work/last.log" 2>&1; then r=yes; else r=no; fi; if [ "$r" = "$wish" ]; then good "$text"; else bad "$text"; tail -5 "$work/last.log"; fi; }

newkey() { gpg --batch --quiet --passphrase '' --quick-generate-key "$1" ed25519 sign never 2>/dev/null; gpg --with-colons --list-keys "$1" 2>/dev/null | awk -F: '/^fpr/{print $10; exit}'; }
key=$(newkey "throwaway one") other=$(newkey "throwaway two")
address=http://127.0.0.1:$port/apt
"$here/build.sh" "$packages" "$work/site/apt" "$address" "$key" 2> /dev/null
cp -R "$work/site/apt" "$work/original"
python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$work/site" > "$work/server.log" 2>&1 & server=$!
trap 'kill $server 2>/dev/null; gpgconf --kill all' EXIT
until curl -fs -o /dev/null "$address/mekkyz.sources"; do sleep 0.1; done

fresh() { # a computer that has never seen the source
  rm -rf "${work:?}/root"; mkdir -p "$work"/root/{etc/apt/{apt.conf.d,preferences.d,sources.list.d,trusted.gpg.d},var/lib/apt/lists/partial,var/lib/dpkg/{info,updates},var/cache/apt/archives/partial,var/log/apt}
  : > "$work/root/var/lib/dpkg/status"; : > "$work/root/etc/apt/sources.list"
  curl -fsSLo "$work/root/etc/apt/sources.list.d/mekkyz.sources" "$address/mekkyz.sources"
}
options=(-o Dir="$work/root" -o Dir::State::status="$work/root/var/lib/dpkg/status" -o Dir::Etc::Trusted="$work/root/etc/apt/trusted.gpg" -o APT::Sandbox::User= -o Dir::Bin::dpkg=/usr/bin/dpkg -o DPkg::Options::=--root="$work/root" -o DPkg::Options::=--force-not-root -o DPkg::Options::=--log=/dev/null -o DPkg::Path="$PATH" -o Acquire::Retries=0 -o Acquire::Languages=none -o Debug::NoLocking=1 -o APT::Get::Assume-Yes=1)
# The settings of this computer are never read, not even its hooks.
printf 'Dir "%s";\nDir::State::status "%s";\n' "$work/root" "$work/root/var/lib/dpkg/status" > "$work/apt.conf"; export APT_CONFIG=$work/apt.conf
update() { apt-get "${options[@]}" -o APT::Update::Error-Mode=any update; }
restore() { rm -rf "$work/site/apt"; cp -R "$work/original" "$work/site/apt"; }

fresh
expect yes "update accepts the signature" update
grep -q "^W:" "$work/last.log" && { bad "update warns"; cat "$work/last.log"; }
expect yes "install" fakeroot apt-get "${options[@]}" install ymlio
expect yes "the program starts" "$work/root/usr/bin/ymlio" --version
expect yes "completion for bash is there" test -s "$work/root/usr/share/bash-completion/completions/ymlio"
expect yes "completion for zsh is there" test -s "$work/root/usr/share/zsh/vendor-completions/_ymlio"
expect yes "completion for fish is there" test -s "$work/root/usr/share/fish/vendor_completions.d/ymlio.fish"
expect yes "the manual page can be read" man --warnings -E UTF-8 -l "$work/root/usr/share/man/man1/ymlio.1.gz"
apt-get "${options[@]}" -o APT::Architecture=arm64 -o APT::Architectures::=arm64 update > "$work/last.log" 2>&1
expect yes "arm64 finds its package" bash -c "cd $work && apt-get ${options[*]} -o APT::Architecture=arm64 download ymlio:arm64 && dpkg-deb -f ymlio_*_arm64.deb Architecture | grep -qx arm64"

# a newer version appears
newer=$work/newer; mkdir -p "$newer"
for file in "$packages"/*.deb; do dpkg-deb -R "$file" "$work/x"; sed -i 's/^Version:.*/Version: 99.0.0/' "$work/x/DEBIAN/control"; a=$(dpkg-deb -f "$file" Architecture); fakeroot dpkg-deb -b "$work/x" "$newer/ymlio_99.0.0_$a.deb" > /dev/null; rm -rf "$work/x"; done
cp "$packages"/*.deb "$newer/"
rm -rf "$work/site/apt"; "$here/build.sh" "$newer" "$work/site/apt" "$address" "$key" 2> /dev/null
expect yes "update sees the new version" update
expect yes "upgrade" fakeroot apt-get "${options[@]}" upgrade
expect yes "99.0.0 is installed" bash -c "dpkg-query --admindir=$work/root/var/lib/dpkg -W ymlio | grep -q 99.0.0"
expect yes "an old version can still be asked for" fakeroot apt-get "${options[@]}" --allow-downgrades install ymlio=1.0.0
expect yes "remove" fakeroot apt-get "${options[@]}" purge ymlio
expect no "no program is left" test -e "$work/root/usr/bin/ymlio"

# attacks: each one must be refused
restore; fresh; sed -i 's/^Version: 1.0.0/Version: 6.6.6/' "$work"/site/apt/dists/stable/main/binary-amd64/Packages; gzip -9nkf "$work"/site/apt/dists/stable/main/binary-amd64/Packages
expect no "changed package list is refused" update
restore; fresh; update > /dev/null 2>&1; printf x | dd of="$work/site/apt/pool/$(basename "$packages"/*_amd64.deb)" bs=1 seek=5000 conv=notrunc 2> /dev/null
expect no "changed package is refused" fakeroot apt-get "${options[@]}" install ymlio
restore; fresh; rm -rf "$work/site/apt"; "$here/build.sh" "$packages" "$work/site/apt" "$address" "$other" 2> /dev/null
expect no "signature of another key is refused" update
restore; fresh; rm "$work"/site/apt/dists/stable/{InRelease,Release.gpg}
expect no "a source without signature is refused" update
echo "problems: $problems"; exit $((problems > 0))

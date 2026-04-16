#!/usr/bin/env bash
# Tries install.sh with a small web server on this computer and stand-ins for the programs.
set -euo pipefail

script=$(cd "$(dirname "$0")/.." && pwd)/install.sh
work=$(mktemp -d)
server=
# shellcheck disable=SC2086 # these can be two numbers
trap 'if [ -n "$server" ]; then kill $server; fi; rm -rf "$work"' EXIT

# the files of a release
release=$work/site/good/download/v1.0.0
mkdir -p "$release" "$work/site/good/latest" "$work/fake"
for target in linux-x86_64 linux-aarch64 darwin-x86_64 darwin-aarch64 windows-x86_64 windows-aarch64; do
  name=confq-1.0.0-$target
  mkdir "$work/$name"
  case $target in windows-*) program=confq.exe ;; *) program=confq ;; esac
  # the long line makes the file so large that half of it can be missing
  printf '#!/bin/sh\necho %s\n# %s\n' "$target" "$(head -c 60000 /dev/urandom | base64 -w 0)" > "$work/$name/$program"
  case $target in
    windows-*) (cd "$work" && python3 -m zipfile -c "$release/$name.zip" "$name") ;;
    *) tar -czf "$release/$name.tar.gz" -C "$work" "$name" ;;
  esac
done
(cd "$release" && sha256sum -- * > "$work/checksums.txt" && mv "$work/checksums.txt" .)
# a release from before the new name
older=$work/site/good/download/v0.9.0
mkdir "$older" "$work/ymlio-0.9.0-linux-x86_64"
printf '#!/bin/sh\necho older\n' > "$work/ymlio-0.9.0-linux-x86_64/ymlio"
tar -czf "$older/ymlio-0.9.0-linux-x86_64.tar.gz" -C "$work" ymlio-0.9.0-linux-x86_64
(cd "$older" && sha256sum ./*.gz | sed 's, \./, ,' > checksums.txt)
ln -s ../download/v1.0.0 "$work/site/good/latest/download"
cp -RL "$work/site/good" "$work/site/changed"
find "$work/site/changed" -name '*linux-x86_64.tar.gz' -exec sh -c 'printf x >> "$1"' sh {} \;

cat > "$work/server.py" <<'PYTHON'
import functools, http.server, sys


class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if not self.path.startswith("/broken/"):
            return super().do_GET()
        self.path = self.path.replace("/broken/", "/good/")
        if not self.path.endswith(".tar.gz"):
            return super().do_GET()
        # names the whole size, sends the half and hangs up
        with open(self.translate_path(self.path), "rb") as file:
            data = file.read()
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data[: len(data) // 2])
        self.close_connection = True


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=sys.argv[1]))
print(server.server_port, flush=True)
server.serve_forever()
PYTHON
python3 "$work/server.py" "$work/site" > "$work/port" 2> "$work/server.log" &
server=$!
for _ in $(seq 100); do [ -s "$work/port" ] && break; sleep 0.1; done
address=http://127.0.0.1:$(cat "$work/port")

home=$work/home problems=0 system=
fine() { echo "ok       $1"; }
problem() { echo "PROBLEM  $1"; sed 's/^/         /' "$work/log"; problems=$((problems + 1)); }

try() { # EXIT_CODE EXPECTED_WORDS TEXT SITE SHELL [VARIABLE=VALUE]...
  local wanted=$1 words=$2 text=$3 site=$4 shell=$5 code=0
  shift 5
  rm -rf "$work/temporary"
  mkdir -p "$home" "$work/temporary"
  # shellcheck disable=SC2086 # "busybox sh" is two words
  env -i HOME="$home" PATH="$system/usr/bin:/bin" TMPDIR="$work/temporary" CONFQ_RELEASES="$address/$site" "$@" \
    $shell < "$script" > "$work/log" 2>&1 || code=$?
  if [ "$code" != "$wanted" ] || ! grep -qF -- "$words" "$work/log"; then
    problem "$text: exit code $code"
  elif [ -n "$(ls -A "$work/temporary")" ] || [ -e "$home/.local/bin/.confq.new" ]; then
    problem "$text: something is left behind"
  else
    fine "$text"
  fi
}
installed() { # EXPECTED_WORD FILE
  if [ "$("$2" 2> /dev/null)" = "$1" ]; then fine "  and it is the program for $1"; else problem "$2 is not the program for $1"; fi
}
nothing() { if [ -e "$home/.local" ]; then problem "something was installed"; else fine "  and nothing was installed"; fi; }
pretend() { # SYSTEM PROCESSOR
  # shellcheck disable=SC2016 # the first argument of the stand-in, not of this script
  printf '#!/bin/sh\ncase $1 in -s) echo %s ;; -m) echo %s ;; esac\n' "$1" "$2" > "$work/fake/uname"
  chmod +x "$work/fake/uname"
  system=$work/fake:
  rm -rf "$home"
}

pretend Linux x86_64
for shell in sh bash "busybox sh"; do
  command -v "${shell%% *}" > /dev/null || continue
  rm -rf "$home"
  try 0 "confq 1.0.0 is now in" "new, with $shell" good "$shell"
  installed linux-x86_64 "$home/.local/bin/confq"
  installed linux-x86_64 "$home/.local/bin/ymlio"
done
try 0 "confq 1.0.0 is now in" "again, over the old one" good sh
try 0 "with space/confq" "a certain version and folder" good sh CONFQ_VERSION=v1.0.0 "CONFQ_FOLDER=$home/with space"
installed linux-x86_64 "$home/with space/confq"
rm -rf "$home"
try 0 "ymlio 0.9.0 is now in" "an older version, with the older variables" good sh YMLIO_VERSION=0.9.0 "YMLIO_FOLDER=$home/older"
installed older "$home/older/ymlio"
if [ -e "$home/older/confq" ]; then problem "an older version has the new name"; else fine "  and it has only its own name"; fi
try 0 "confq 1.0.0 is now in" "the new version over the older one" good sh "CONFQ_FOLDER=$home/older" YMLIO_FOLDER=/nowhere
installed linux-x86_64 "$home/older/ymlio"
try 1 "could not load" "a version that does not exist" good sh CONFQ_VERSION=9.9.9

# the project where a version is, with a curl that loads nothing
printf '#!/bin/sh\nexit 1\n' > "$work/fake/curl"
chmod +x "$work/fake/curl"
for pair in v1.3.0:ymlio 1.10.2:confq 1.4.0:confq 0.1.5:ymlio; do
  try 1 "https://github.com/mekkyz/${pair#*:}/releases/download/v$(echo "${pair%:*}" | tr -d v)/" "the project of ${pair%:*}" good sh \
    "CONFQ_VERSION=${pair%:*}" CONFQ_RELEASES=
done
rm "$work/fake/curl"

rm -rf "$home"
try 1 "the checksum of confq-1.0.0-linux-x86_64.tar.gz is wrong" "a changed file" changed sh
nothing
try 1 "could not load" "a download that breaks off" broken sh
nothing

size=$(wc -c < "$script")
for part in 1 2 3; do
  head -c $((size * part / 4)) "$script" > "$work/part.sh"
  env -i HOME="$home" PATH=/usr/bin:/bin CONFQ_RELEASES="$address/good" sh < "$work/part.sh" > "$work/log" 2>&1 || true
  if [ -e "$home/.local" ]; then problem "$part of 4 parts of the script"; else fine "$part of 4 parts of the script do nothing"; fi
done

for pair in "Linux aarch64 linux-aarch64" "Darwin arm64 darwin-aarch64" "Darwin x86_64 darwin-x86_64" "MINGW64_NT-10.0 x86_64 windows-x86_64"; do
  read -r name processor target <<< "$pair"
  pretend "$name" "$processor"
  try 0 "confq 1.0.0 is now in" "as $name $processor" good sh
  case $target in windows-*) program=confq.exe ;; *) program=confq ;; esac
  installed "$target" "$home/.local/bin/$program"
  installed "$target" "$home/.local/bin/${program/confq/ymlio}"
done
pretend Linux x86_64
mkdir -p "$home/.local/bin/confq"
try 1 "is a folder" "a folder in the place of the program" good sh
[ -z "$(ls -A "$home/.local/bin/confq")" ] || problem "something was put into that folder"

# a server with https that sends everybody on to http
if command -v openssl > /dev/null; then
  openssl req -x509 -newkey rsa:2048 -nodes -keyout "$work/key.pem" -out "$work/cert.pem" -days 2 -subj /CN=localhost \
    -addext subjectAltName=DNS:localhost 2> /dev/null
  cat > "$work/tls.py" <<'PYTHON'
import http.server, ssl, sys


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(302)
        self.send_header("Location", sys.argv[2] + self.path)
        self.send_header("Content-Length", "0")
        self.end_headers()


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(sys.argv[1] + "/cert.pem", sys.argv[1] + "/key.pem")
server.socket = context.wrap_socket(server.socket, server_side=True)
print(server.server_port, flush=True)
server.serve_forever()
PYTHON
  python3 "$work/tls.py" "$work" "$address" > "$work/tls-port" 2> "$work/tls.log" &
  server="$server $!"
  for _ in $(seq 100); do [ -s "$work/tls-port" ] && break; sleep 0.1; done
  secure=https://localhost:$(cat "$work/tls-port")/good
  pretend Linux x86_64
  try 1 "could not load" "https that leads to http, with curl" good sh "CONFQ_RELEASES=$secure" "CURL_CA_BUNDLE=$work/cert.pem"
  nothing
  if command -v wget > /dev/null; then
    # the same tools without curl
    mkdir "$work/tools"
    for tool in /usr/bin/* /bin/*; do ln -sf "$tool" "$work/tools/"; done
    rm "$work/tools/curl"
    printf 'ca_certificate = %s\n' "$work/cert.pem" > "$work/wgetrc"
    try 1 "leads to an address without https" "https that leads to http, with wget" good sh \
      "PATH=$work/fake:$work/tools" "CONFQ_RELEASES=$secure" "WGETRC=$work/wgetrc"
    nothing
    try 0 "confq 1.0.0 is now in" "with wget" good sh "PATH=$work/fake:$work/tools"
  fi
fi
pretend FreeBSD amd64
try 1 "there is no program for FreeBSD" "FreeBSD gets a clear answer" good sh
pretend Linux riscv64
try 1 "there is no program for riscv64" "another processor gets a clear answer" good sh

echo "problems: $problems"
[ "$problems" = 0 ]

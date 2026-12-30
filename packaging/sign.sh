#!/usr/bin/env bash
# The key that signs releases, and signing with it (docs/releasing.md, "Signing a release"). All of it is done by OpenSSL (3.0 or newer), so
# nobody depends on this script.
#
# usage: packaging/sign.sh new-key FILE      makes a key pair: FILE is its private half, protected by a password that OpenSSL asks for
#        packaging/sign.sh public-key [FILE] prints the public half as apps/fantasymapcraft/src/update-keys.txt has it
#        packaging/sign.sh dist [FOLDER] [FILE]
#                                            joins the lists of checksums in FOLDER (default dist/release) into SHA256SUMS.txt, and signs that
#                                            into SHA256SUMS.txt.sig
#        packaging/sign.sh packages [LIST] [FILE]
#                                            signs the list of packages to download (default community/packages.toml) into LIST.sig
#
# The private half is a PKCS#8 file in PEM ("BEGIN ENCRYPTED PRIVATE KEY"), the signature 64 bytes of Ed25519 over SHA256SUMS.txt, or
# over a line with the SHA-256 of the list of packages: others write in that list, and none of their text may be signed as if it were ours.
#
# Without FILE the private half is read from FANTASYMAPCRAFT_UPDATE_KEY, all of its text, as a workflow gives a secret to a step, and its password, if
# it has one, from FANTASYMAPCRAFT_UPDATE_KEY_PASSWORD. Neither is printed, written to a file or given to a program as an argument.
set -euo pipefail
# A caller's `bash -x` would print the key.
set +x
umask 077
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# The list the program is built with; another one to try the script with.
KEYS="${FANTASYMAPCRAFT_UPDATE_KEYS:-$ROOT/apps/fantasymapcraft/src/update-keys.txt}"

fail() { echo "error: $*" >&2; exit 1; }
usage() { sed -n '5,11p' "$0"; exit 2; }
command -v openssl >/dev/null || fail "openssl is not here"

# Taken out of the environment, so that no program started here has it but by `with_key`.
KEY_TEXT="${FANTASYMAPCRAFT_UPDATE_KEY:-}"
unset FANTASYMAPCRAFT_UPDATE_KEY

# Runs openssl with the private half as its -inkey or -in ($1), from the file $2 or from the environment.
with_key() {
  local option="$1" file="$2" from=()
  shift 2
  if [[ -n "${FANTASYMAPCRAFT_UPDATE_KEY_PASSWORD:-}" ]]; then from=(-passin env:FANTASYMAPCRAFT_UPDATE_KEY_PASSWORD); fi
  if [[ -n "$file" ]]; then
    openssl "$@" "$option" "$file" "${from[@]}"
  elif [[ -n "$KEY_TEXT" ]]; then
    # A pipe: `printf` is the shell's own, so the key is in no list of processes. Without a password given, none is asked for.
    [[ ${#from[@]} -gt 0 ]] || from=(-passin pass:)
    openssl "$@" "$option" <(printf '%s\n' "$KEY_TEXT") "${from[@]}"
  else
    fail "name the file of the private key, or give its text in FANTASYMAPCRAFT_UPDATE_KEY"
  fi
}

# The public half of the key in file $1 (or the environment's), as 64 hexadecimal digits.
public_hex() {
  local der
  der="$(with_key -in "$1" pkey -pubout -outform DER | od -An -v -tx1 | tr -d ' \n')" || fail "the private key could not be read"
  # The twelve bytes before an Ed25519 key say that it is one (RFC 8410).
  [[ "$der" =~ ^302a300506032b6570032100([0-9a-f]{64})$ ]] || fail "this is no Ed25519 key"
  echo "${BASH_REMATCH[1]}"
}

# Signs the file $1 with the key in $2 (or the environment's) into $3, if the program knows that key, which is `key` then.
sign() {
  key="$(public_hex "$2")"
  grep -qE "^$key([[:space:]]|#|$)" "$KEYS" || fail "the program does not know this key ($key): it has to be in ${KEYS#"$ROOT"/} one version before"
  with_key -inkey "$2" pkeyutl -sign -rawin -in "$1" >"$3" || fail "nothing was signed"
  [[ "$(stat -c %s "$3")" = 64 ]] || fail "the signature is not one of Ed25519"
}

case "${1:-}" in
  new-key)
    [[ $# = 2 ]] || usage
    [[ ! -e "$2" ]] || fail "$2 is there already"
    # target/ is a build's, and never committed: tests make keys there.
    case "$(realpath -m "$2")/" in "$ROOT"/target/*) ;; "$ROOT"/*) fail "keep the key outside the repository" ;; esac
    if [[ -n "${FANTASYMAPCRAFT_UPDATE_KEY_PASSWORD:-}" ]]; then out=(-pass env:FANTASYMAPCRAFT_UPDATE_KEY_PASSWORD); else out=(); fi
    openssl genpkey -algorithm ED25519 -aes-256-cbc "${out[@]}" -out "$2" || { rm -f "$2"; fail "no key was made"; }
    head -1 "$2" | grep -q ENCRYPTED || { rm -f "$2"; fail "the key would not have been protected, so it was removed"; }
    echo "The private half is in $2. Keep two copies of it and its password apart from each other; neither can be made again."
    echo "Its public half (it asks for the password once more):"
    public_hex "$2"
    ;;
  public-key)
    [[ $# -le 2 ]] || usage
    public_hex "${2:-}"
    ;;
  dist)
    [[ $# -le 3 ]] || usage
    cd "${2:-$ROOT/dist/release}"
    shopt -s nullglob
    lists=(SHA256SUMS-*.txt)
    [[ ${#lists[@]} -gt 0 ]] || fail "$PWD has no lists of checksums (SHA256SUMS-….txt): the packaging scripts make them"
    for list in "${lists[@]}"; do
      if [[ "$list" == *-trial.txt ]]; then fail "$list is of trial packages, which are not released: take them out of $PWD"; fi
      sha256sum --check --quiet --strict "$list" || fail "a file is not the one its list has ($list)"
    done
    rm -f SHA256SUMS.txt SHA256SUMS.txt.sig
    sort -u "${lists[@]}" | sort -k2 >SHA256SUMS.txt.part
    [[ -z "$(awk '{ print $2 }' SHA256SUMS.txt.part | uniq -d)" ]] || fail "two lists have the same file with different checksums"
    # What is given out and not on the list would be a file no program installs and nobody can check.
    for file in *; do
      case "$file" in SHA256SUMS*) continue ;; esac
      grep -qF "  $file" SHA256SUMS.txt.part || fail "$file is on no list of checksums"
    done
    sign SHA256SUMS.txt.part "${3:-}" SHA256SUMS.txt.sig.part
    chmod 644 SHA256SUMS.txt.part SHA256SUMS.txt.sig.part
    mv SHA256SUMS.txt.part SHA256SUMS.txt
    mv SHA256SUMS.txt.sig.part SHA256SUMS.txt.sig
    echo "==> $PWD/SHA256SUMS.txt ($(wc -l <SHA256SUMS.txt) files) and SHA256SUMS.txt.sig, by the key $key"
    ;;
  packages)
    [[ $# -le 3 ]] || usage
    list="${2:-$ROOT/community/packages.toml}"
    [[ -f "$list" ]] || fail "$list is not there"
    trap 'rm -f "$list.line.part" "$list.sig.part"' EXIT
    # As `signed_as` in apps/fantasymapcraft/src/downloads.rs has it.
    echo "fantasymapcraft-package-list sha256 $(sha256sum <"$list" | cut -d' ' -f1)" >"$list.line.part"
    sign "$list.line.part" "${3:-}" "$list.sig.part"
    chmod 644 "$list.sig.part"
    mv "$list.sig.part" "$list.sig"
    echo "==> $list.sig, by the key $key"
    ;;
  *) usage ;;
esac

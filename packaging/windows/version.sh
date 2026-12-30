# shellcheck shell=bash
# Public SemVer and MSI ordering are separate: every distributed package advances the latter.
msi_number() {
  local value="$1" a b c
  [[ "$value" =~ ^(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,4})$ ]] || return 1
  IFS=. read -r a b c <<<"$value"
  (( a <= 255 && b <= 255 && c <= 65535 )) || return 1
  echo "$((a * 16777216 + b * 65536 + c))"
}
check_msi_version() {
  local current previous
  current="$(msi_number "${FANTASYMAPCRAFT_MSI_VERSION:-}")" &&
    previous="$(msi_number "${FANTASYMAPCRAFT_PREVIOUS_MSI_VERSION:-}")" &&
    (( current > previous )) || {
      echo 'error: set FANTASYMAPCRAFT_MSI_VERSION and FANTASYMAPCRAFT_PREVIOUS_MSI_VERSION; the new MSI version must increase (255.255.65535 maximum)' >&2
      return 1
    }
  NUMBERS="$FANTASYMAPCRAFT_MSI_VERSION"
}

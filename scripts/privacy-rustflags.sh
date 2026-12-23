#!/usr/bin/env bash
# Source this script, then call ogre_privacy_rustflags [target] [extra rustc flags...].
# Cargo's encoded flags preserve spaces in local paths and override lower-priority
# RUSTFLAGS/target settings, so preserve the configured effective flags first.
ogre_privacy_rustflags() {
  local target="${1:-}" target_key target_var encoded flag path dest
  shift || true
  local sep=$'\x1f'
  local flags=()
  if [[ -n "${CARGO_ENCODED_RUSTFLAGS:-}" ]]; then
    encoded="${CARGO_ENCODED_RUSTFLAGS}"
  else
    target_key="$(printf '%s' "${target}" | tr '[:lower:]-' '[:upper:]_')"
    target_var="CARGO_TARGET_${target_key}_RUSTFLAGS"
    read -r -a flags <<< "${RUSTFLAGS:-${!target_var:-}}"
    encoded=""
    # Bash 3.2 (the default macOS shell) treats an empty array expansion
    # as an unbound variable under set -u. Test the first element safely
    # before expanding the array; read -a creates contiguous indices.
    if [[ "${flags[0]+present}" == present ]]; then
      for flag in "${flags[@]}"; do
        encoded+="${encoded:+${sep}}${flag}"
      done
    fi
  fi
  # More specific replacements follow broad HOME mapping (rustc uses last match).
  for path in "${HOME:-}" "${ROOT_DIR}" "${CARGO_HOME:-${HOME}/.cargo}" "${RUSTUP_HOME:-${HOME}/.rustup}" "${CARGO_TARGET_DIR:-${ROOT_DIR}/target}"; do
    [[ -n "${path}" && "${path}" = /* && "${path}" != / ]] || continue
    case "${path}" in
      "${ROOT_DIR}") dest="/ogre-src" ;;
      "${CARGO_HOME:-${HOME}/.cargo}") dest="/cargo" ;;
      "${RUSTUP_HOME:-${HOME}/.rustup}") dest="/rustup" ;;
      "${CARGO_TARGET_DIR:-${ROOT_DIR}/target}") dest="/ogre-target" ;;
      *) dest="/build-home" ;;
    esac
    encoded+="${encoded:+${sep}}--remap-path-prefix=${path}=${dest}"
    # macOS and symlinked build directories may be resolved to physical paths.
    if [[ -d "${path}" ]]; then
      local physical
      physical="$(cd "${path}" && pwd -P)"
      if [[ "${physical}" != "${path}" ]]; then
        encoded+="${sep}--remap-path-prefix=${physical}=${dest}"
      fi
    fi
  done
  for flag in "$@"; do
    encoded+="${encoded:+${sep}}${flag}"
  done
  export CARGO_ENCODED_RUSTFLAGS="${encoded}"
}

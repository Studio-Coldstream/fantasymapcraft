# shellcheck shell=bash
# Hash the WASM first, then the glue that names it, then substitute the page's references.
fingerprint_web() {
  local dir="$1" wasm js icon snippets
  wasm="fantasymapcraft-web_bg-$(sha256sum "$dir/fantasymapcraft-web_bg.wasm" | cut -d' ' -f1).wasm"
  mv "$dir/fantasymapcraft-web_bg.wasm" "$dir/$wasm"
  sed -i "s/fantasymapcraft-web_bg.wasm/$wasm/g" "$dir/fantasymapcraft-web.js"
  # Pieces of JavaScript from libraries, which the glue imports; the folders in it are named by library, not by what the pieces say.
  if [[ -d "$dir/snippets" ]]; then
    snippets="snippets-$(cd "$dir/snippets" && find . -type f | LC_ALL=C sort | xargs -d '\n' sha256sum | sha256sum | cut -d' ' -f1)"
    mv "$dir/snippets" "$dir/$snippets"
    # Only where the glue fetches them: the program itself asks for them by the old names, which the glue answers to.
    sed -i -E "s#(from ['\"]\./)snippets/#\1$snippets/#g" "$dir/fantasymapcraft-web.js"
  fi
  js="fantasymapcraft-web-$(sha256sum "$dir/fantasymapcraft-web.js" | cut -d' ' -f1).js"
  mv "$dir/fantasymapcraft-web.js" "$dir/$js"
  icon="icon-$(sha256sum "$dir/icon.svg" | cut -d' ' -f1).svg"
  mv "$dir/icon.svg" "$dir/$icon"
  sed -i -e "s/fantasymapcraft-web.js/$js/g" -e "s/icon.svg/$icon/g" "$dir/index.html"
  # A newer wasm-bindgen may name its file otherwise, and the page would then ask for one that is not there.
  if ! grep -qF "$wasm" "$dir/$js" || ! grep -qF "./$js" "$dir/index.html" ||
    ! grep -qF "$icon" "$dir/index.html" || { [[ -n "${snippets:-}" ]] && ! grep -qF "./$snippets/" "$dir/$js"; }; then
    echo "error: the page does not name its files by their new names" >&2
    return 1
  fi
}

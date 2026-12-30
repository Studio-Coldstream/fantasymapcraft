# shellcheck shell=bash
# Shared by package.sh and the generated-metadata tests. No Mac tools needed here.
mac_metadata() {
  # Only workspace versions are packaged: no override that could disagree with the programs.
  VERSION="$(workspace_package version)"
  [[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$ ]] || {
    echo "error: invalid workspace version: $VERSION" >&2; return 2;
  }
  NAME="fantasymapcraft-$VERSION$NAME_SUFFIX-macos-aarch64"
  MIN_MACOS=11.0
}

# The type of a map is told, so that Finder names it. That the app opens one (CFBundleDocumentTypes) is not, as a map double-clicked in Finder
# does not reach it yet: the Mac would start it and then say that it cannot open maps. And a map is not told to be a ZIP archive, which it is
# inside: Finder would unpack it.
mac_plist() {
  cat <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleIdentifier</key><string>$APP_ID</string>
  <key>CFBundleName</key><string>FantasyMapCraft</string>
  <key>CFBundleDisplayName</key><string>FantasyMapCraft</string>
  <key>CFBundleExecutable</key><string>fantasymapcraft</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>${VERSION%%[-+]*}</string>
  <key>CFBundleVersion</key><string>${VERSION%%[-+]*}</string>
  <key>CFBundleIconFile</key><string>FantasyMapCraft.icns</string>
  <key>LSMinimumSystemVersion</key><string>$MIN_MACOS</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.graphics-design</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSRequiresAquaSystemAppearance</key><false/>
  <key>UTExportedTypeDeclarations</key><array><dict>
    <key>UTTypeIdentifier</key><string>$APP_ID.fmap</string>
    <key>UTTypeDescription</key><string>FantasyMapCraft map</string>
    <key>UTTypeConformsTo</key><array><string>public.data</string><string>public.content</string></array>
    <key>UTTypeTagSpecification</key><dict>
      <key>public.filename-extension</key><array><string>fmap</string></array>
      <key>public.mime-type</key><string>application/vnd.coldstream.fantasymapcraft+zip</string>
    </dict>
  </dict></array>
</dict></plist>
EOF
}

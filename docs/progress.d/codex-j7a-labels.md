# Session fonts and registered label commands

J7a (D166), R5 EH1a and R5.5 TE3: engine sessions and prepared preview/export jobs share host-supplied faces. Tools register label.add/edit/restyle/move for World/City Names with point or curve anchors, style lookup, bounded parameters and one undo step per command. No roadmap checkbox changes.


R5 EH1a and R5.5 TE3: engine accepts host-parsed faces and embeds no fonts. Platform owns the optional build script under the repository OS-access rule (no lint exception); tools parse its four allowlisted faces once per process for desktop, CLI and MCP. Source Serif 4 Regular comes from latin-manifest.txt; Noto Sans Hebrew, Arabic and Devanagari Regular come from manifest.txt. Unmodified OFL-1.1 bytes and provenance remain in the pinned craft-fonts checkout; development styles identify them by SHA-256. Tests use the existing craft-fonts dev input independently of the build option.

Build with fonts: `CRAFT_FONTS_DIR=<abs path> cargo build -p fantasymapcraft-cli -p fantasymapcraft`. Without that variable hosts have no label faces and report NoFonts; add `CRAFT_FONTS_REQUIRED=1` to require valid build input. Font-enabled packages must ship the four families' OFL licences recorded in ATTRIBUTION.md and NOTICE.

Tools check warnings using only the edited label, without refusing edits on warning-check failure; blank text is refused. Hit queries use session faces; canvas tile fonts remain J7b. Refusal coverage includes locks, non-label ids and Battle. No roadmap checkbox changes.

Second review: MCP installs host faces for every session; font builds verify bytes and manifest hashes against the engine’s style identities.

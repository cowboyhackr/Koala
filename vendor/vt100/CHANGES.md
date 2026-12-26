This is the GPUI-only copy of vt100 0.16.2 from crates.io (MIT, see LICENSE).
The original crate checksum is 054ff75fb8fa83e609e685106df4faeffdf3a735d3c74ebce97ec557d5d36fd9.
Only the runtime files are included.

Upstream computes cell occupancy in both screen.rs and cell.rs using unicode-width.
Both now call cell_width in lib.rs. Cursor movement, insert mode and selections
use the same widths as the installed reference terminal. Keep both calls when
updating the crate. The table records the results of the xterm.js Unicode 6
provider for printable Unicode scalars. Its license is in LICENSE-xterm.

Run node terminal-widths.cjs from the gpui directory to check the table.
To regenerate it after reviewing a dependency update, add --write.

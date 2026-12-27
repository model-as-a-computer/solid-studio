//! Native Makepad desktop entry point for `solid-studio`.
//! Uses `FontSet::System` on macOS so PingFang SC renders crisp industrial CJK glyphs
//! alongside IBM Plex Sans with zero tofu boxes.

use makepad_widgets::*;
pub use solid_studio::*;

app_main!(App, font_set: System);

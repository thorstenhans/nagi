//! Osaka Jade, from omacom/omarchy-osaka-jade-theme `colors.toml` (MIT).

pub const PAGE: u32 = 0x111c18;
pub const TEXT: u32 = 0xc1c497;
pub const SELECTION: u32 = 0x32473b;
pub const SELECTED_TEXT: u32 = 0xf7e8b2;
pub const MUTED: u32 = 0x53685b;
/// The theme's `dark_foreground`.
pub const QUOTE: u32 = 0x81b8a8;
pub const ACCENT: u32 = 0x509475;
pub const CODE_BACKGROUND: u32 = 0x23372b;

pub const FONT_FAMILY: &str = "IBM Plex Mono";
pub const FONT_SIZE: f32 = 20.0;
/// Line height as a multiple of the font's natural (ascent + descent) height.
pub const LINE_HEIGHT: f32 = 1.4;
/// Status bar text, the theme's `dark_foreground`.
pub const BAR: u32 = QUOTE;
pub const PANEL: u32 = CODE_BACKGROUND;
/// The theme's red.
pub const MISSPELLED: u32 = 0xff5345;
pub const MATCH: u32 = 0x725b18;
pub const CURRENT_MATCH: u32 = 0xb36b20;

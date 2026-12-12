//! Colors modelled on Zed's One Dark and One Light themes.

use gpui::{Rgba, Window, WindowAppearance, rgb};

#[derive(Clone, Copy)]
pub struct Theme {
    pub background: Rgba,
    pub surface: Rgba,
    pub border: Rgba,
    pub border_strong: Rgba,
    pub hover: Rgba,
    pub active: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub text_faint: Rgba,
    pub accent: Rgba,
    pub accent_text: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub error: Rgba,
    pub error_surface: Rgba,
    pub knob: Rgba,
    pub track_off: Rgba,
}

impl Theme {
    pub fn for_window(window: &Window) -> Self {
        match window.appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
            _ => Self::light(),
        }
    }

    pub fn dark() -> Self {
        Theme {
            background: rgb(0x282c33),
            surface: rgb(0x2f343e),
            border: rgb(0x363c46),
            border_strong: rgb(0x464b57),
            hover: rgb(0x363c46),
            active: rgb(0x454a56),
            text: rgb(0xdce0e5),
            text_muted: rgb(0xa9afbc),
            text_faint: rgb(0x878a98),
            accent: rgb(0x74ade8),
            accent_text: rgb(0x1b1e23),
            success: rgb(0xa1c181),
            warning: rgb(0xdec184),
            error: rgb(0xd07277),
            error_surface: rgb(0x3a2a2e),
            knob: rgb(0xf4f5f7),
            track_off: rgb(0x464b57),
        }
    }

    pub fn light() -> Self {
        Theme {
            background: rgb(0xfafafa),
            surface: rgb(0xffffff),
            border: rgb(0xe2e2e3),
            border_strong: rgb(0xc9c9ca),
            hover: rgb(0xeaeaeb),
            active: rgb(0xdfdfe0),
            text: rgb(0x242529),
            text_muted: rgb(0x58585a),
            text_faint: rgb(0x7e8086),
            accent: rgb(0x5c78e2),
            accent_text: rgb(0xffffff),
            success: rgb(0x669f59),
            warning: rgb(0xa48819),
            error: rgb(0xd36151),
            error_surface: rgb(0xfbeceb),
            knob: rgb(0xffffff),
            track_off: rgb(0xc9c9ca),
        }
    }
}

use gtk4::{gdk, glib};
use qrcode::{Color, QrCode};

const DOT: usize = 8;
const MARGIN: usize = 4;
const INK: u8 = 0;
const PAPER: u8 = 255;

fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for character in text.chars() {
        if matches!(character, '\\' | ';' | ',' | ':' | '"') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

pub fn network(ssid: &str, password: Option<&str>, hidden: bool) -> String {
    let ssid = escape(ssid);
    let secret = match password {
        Some(password) => format!("T:WPA;S:{ssid};P:{};", escape(password)),
        None => format!("T:nopass;S:{ssid};"),
    };
    let hidden = if hidden { "H:true;" } else { "" };
    format!("WIFI:{secret}{hidden};")
}

fn pixels(text: &str) -> Option<(Vec<u8>, usize)> {
    let code = QrCode::new(text).ok()?;
    let width = code.width();
    let dots = code.to_colors();
    let side = (width + 2 * MARGIN) * DOT;
    let shade = |x: usize, y: usize| {
        let (x, y) = ((x / DOT).checked_sub(MARGIN), (y / DOT).checked_sub(MARGIN));
        match (x, y) {
            (Some(x), Some(y)) if x < width && y < width => match dots[y * width + x] {
                Color::Dark => INK,
                Color::Light => PAPER,
            },
            _ => PAPER,
        }
    };
    let pixels = (0..side * side).map(|at| shade(at % side, at / side));
    Some((pixels.collect(), side))
}

pub fn picture(text: &str) -> Option<gdk::Texture> {
    let (pixels, side) = pixels(text)?;
    let size = i32::try_from(side).ok()?;
    let pixels = glib::Bytes::from_owned(pixels);
    Some(gdk::MemoryTexture::new(size, size, gdk::MemoryFormat::G8, &pixels, side).into())
}

#[cfg(test)]
#[path = "../tests/unit/qr.rs"]
mod tests;

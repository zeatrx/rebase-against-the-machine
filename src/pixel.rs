use crate::mascot::Mood;
use sourceview5::{
    gdk_pixbuf::{Colorspace, InterpType, Pixbuf},
    glib,
    gtk::gdk::{self, Texture},
};

const MASCOTS: &str = include_str!("../assets/pixel-mascots.txt");

// Each character is one pixel. The sloths share the same fur and mask keys.
fn color(id: &str, key: u8) -> u32 {
    let [light, fur, shadow, mask] = match id {
        "ratm-bloom" => [0xffb3a5, 0xf68b93, 0xcb5d79, 0xa14d64],
        "ratm-snooze" => [0xc4e4ff, 0xa5c7ed, 0x7286b8, 0x645e8b],
        "ratm-pikachu" => [0xffec74, 0xffd537, 0xf7a62e, 0x703937],
        _ => [0xffca83, 0xe8995c, 0xb66540, 0x884735],
    };
    match key {
        b'y' => 0xffd565,
        b'v' => 0x796cdd,
        b'K' if id == "ratm-snooze" => 0x332d4b,
        b'K' => 0x452a32,
        b'X' => 0x2a1929,
        b'W' => 0xfffaff,
        b'C' => 0xfff2d8,
        b'I' => 0xffd89e,
        b'F' => light,
        b'f' => fur,
        b's' => shadow,
        b'm' => mask,
        b'p' => 0xff8493,
        b't' => 0x88e692,
        b'u' => 0x329363,
        b'R' => 0xf64e43,
        _ => unreachable!("missing pixel color {key} in {id}"),
    }
}

fn expression(id: &str, mood: Mood, x: usize, y: usize) -> Option<u8> {
    // Twig's smaller face sits below the branch, left of center.
    let twig = id == "ratm-twig";
    let (eye_y, left, right) = if twig {
        (13, 5, 10)
    } else {
        (10 + usize::from(id == "ratm-snooze"), 6, 15)
    };
    let eye = if x < (left + right) / 2 { left } else { right };
    if !twig && (eye_y..eye_y + 3).contains(&y) && x.abs_diff(eye) == 2 {
        return Some(b'm');
    }
    if (eye_y..eye_y + 3).contains(&y) && x.abs_diff(eye) <= 1 {
        let rows = match mood {
            Mood::Oops => ["XmX", "mXm", "XmX"],
            Mood::Love => ["pmp", "ppp", "mpm"],
            Mood::Nap => ["mmm", "XmX", "mXm"],
            Mood::Wink if eye == left => ["WXm", "XXX", "XXX"],
            Mood::Surprise => ["WWW", "WXW", "WWW"],
            _ => ["mXm", "XmX", "mmm"],
        };
        return Some(rows[y - eye_y].as_bytes()[x + 1 - eye]);
    }
    if twig {
        if (6..10).contains(&x) && (17..19).contains(&y) {
            let rows = match mood {
                Mood::Oops => ["CXXC", "XCCX"],
                Mood::Surprise | Mood::Nap => ["CXXC", "CXXC"],
                _ => ["XXXX", "CppC"],
            };
            return Some(rows[y - 17].as_bytes()[x - 6]);
        }
        return None;
    }
    if (8..14).contains(&x) && (15..18).contains(&y) {
        let rows = match mood {
            Mood::Oops => ["CCCCCC", "CXXXXC", "XCCCCX"],
            Mood::Surprise | Mood::Nap => ["CCXXCC", "CCXXCC", "CCCCCC"],
            _ => ["XXXXXX", "CXppXC", "CCXXCC"],
        };
        return Some(rows[y - 15].as_bytes()[x - 8]);
    }
    None
}

pub fn sprite(id: &str, mood: Option<Mood>) -> Pixbuf {
    let rows = MASCOTS
        .split("\n\n")
        .filter_map(|s| s.split_once('\n'))
        .find(|(name, _)| *name == id)
        .unwrap_or_else(|| panic!("missing pixel icon: {id}"))
        .1;
    let side = rows.lines().count() as i32;
    let mut rgba = Vec::new();
    for (i, key) in rows.lines().flat_map(str::bytes).enumerate() {
        let key = mood
            .and_then(|m| expression(id, m, i % 22, i / 22))
            .unwrap_or(key);
        let pixel = if key == b'.' {
            0
        } else {
            color(id, key) << 8 | 255
        };
        rgba.extend(pixel.to_be_bytes());
    }
    Pixbuf::from_bytes(
        &glib::Bytes::from_owned(rgba),
        Colorspace::Rgb,
        true,
        8,
        side,
        side,
        side * 4,
    )
}

pub fn mascot(id: &str, imported: Option<&Texture>, size: i32) -> Texture {
    let image = if let Some(texture) = imported {
        let pixbuf = gdk::pixbuf_get_from_texture(texture).unwrap();
        pixbuf.scale_simple(22, 22, InterpType::Bilinear).unwrap()
    } else {
        sprite(id, None)
    };
    Texture::for_pixbuf(&image.scale_simple(size, size, InterpType::Nearest).unwrap())
}

#[test]
fn sprites_have_square_grids_and_known_colors() {
    for sprite in MASCOTS.split("\n\n") {
        let (id, rows) = sprite.split_once('\n').unwrap();
        assert_eq!(rows.lines().count(), 22, "{id}");
        for row in rows.lines() {
            assert_eq!(row.len(), 22, "{id}: {row}");
            for key in row.bytes().filter(|&key| key != b'.') {
                color(id, key);
            }
        }
    }
}

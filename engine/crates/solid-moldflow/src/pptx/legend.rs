//! Read the upper axis / colour bar labels rendered by the PTC report
//! template. Match the title and unit ink separately from the number.
//! A missing glyph, resized plot, different unit, or unrecognized layout
//! yields no reading. A scale endpoint is not a measured machine value.
use makepad_zune_png::{
    makepad_zune_core::{bytestream::ZCursor, options::DecoderOptions},
    PngDecoder,
};
use sha2::{Digest, Sha256};

pub(super) struct Legend {
    pub title: &'static str,
    pub key: &'static str,
    pub unit: &'static str,
    pub axis: bool,
    ink: &'static str,
}

// SHA-256 over the one-bit title mask, excluding the dynamic text below it.
// A number from the separate sprue-pressure plot must never populate the
// cavity field, even if the media or slide order changes.
pub(super) const LEGENDS: &[Legend] = &[
    Legend {
        title: "Pressure",
        key: "pressure",
        unit: "MPa",
        axis: false,
        ink: "354f73da041ff5bfa480a992eab0b59e9e7cb44d305bd8a56229189a431df295",
    },
    Legend {
        title: "Temperature",
        key: "temperature",
        unit: "°C",
        axis: false,
        ink: "acb55aa5d5b3d72813bf603d4342771cb4cb8d2d1d2018a02bdc64d1bf167471",
    },
    Legend {
        title: "Max. Shear Rate",
        key: "shear_rate",
        unit: "1/s",
        axis: false,
        ink: "8fafcd46617a684ff02ead2aab0040d82a61c0949a732cf1238dd438c68dd180",
    },
    Legend {
        title: "Max. Cooling Time",
        key: "cooling",
        unit: "s",
        axis: false,
        ink: "21a2b5e0515c5596821dbfe50a4551616450b7149b009b4c1044a207e6701aa8",
    },
    Legend {
        title: "Sprue Pressure",
        key: "sprue_pressure",
        unit: "MPa",
        axis: true,
        ink: "419578b2ec40f37b8431d37b643bd48a9b4bcfe0d51480290b9cc7b4fc4d61d8",
    },
    Legend {
        title: "Clamping Force",
        key: "clamp",
        unit: "t",
        axis: true,
        ink: "0eb1f9968e2469c0568ed3cba674ac0adbb8f6b631e3cdbb0d014c77787ea5e9",
    },
];

// One u16 per column of a ten-pixel-high bitmap. Bit zero is the top.
fn glyph(columns: &[u16]) -> Option<char> {
    Some(match columns {
        [16, 16, 16, 254, 16, 16, 16] => '+',
        [512] => '.',
        [510, 513, 513, 513, 513, 510] => '0',
        [4, 2, 1023] => '1',
        [774, 641, 577, 545, 529, 526] => '2',
        [390, 513, 529, 529, 529, 494] => '3',
        [192, 176, 136, 134, 1023, 128] => '4',
        [412, 523, 521, 521, 521, 497] => '5',
        [510, 545, 529, 529, 529, 486] => '6',
        [1, 1, 897, 97, 29, 3] => '7',
        [494, 529, 529, 529, 529, 494] => '8',
        [414, 545, 545, 545, 529, 510] => '9',
        [1023, 529, 529, 529, 529, 529, 513] => 'E',
        _ => return None,
    })
}

fn number(columns: &[u16]) -> Option<String> {
    let begin = columns.iter().position(|&x| x != 0)?;
    let end = columns.iter().rposition(|&x| x != 0)?;
    let columns = &columns[begin..=end];
    if columns.windows(6).any(|c| c == [0; 6]) {
        return None;
    }
    let raw = columns
        .split(|&x| x == 0)
        .filter(|s| !s.is_empty())
        .map(glyph)
        .collect::<Option<String>>()?;
    let (base, exponent) = raw
        .split_once("E+")
        .map_or((raw.as_str(), None), |(a, b)| (a, Some(b)));
    let (whole, fraction) = base.split_once('.')?;
    if !(1..=5).contains(&whole.len())
        || fraction.len() != 3
        || exponent.is_some_and(|s| s.len() != 2)
        || ![whole, fraction, exponent.unwrap_or("")]
            .iter()
            .all(|s| s.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    Some(raw)
}

pub(super) fn read(png: &[u8], legend: &Legend) -> Option<(String, f64)> {
    const WIDTH: usize = 1100;
    const HEIGHT: usize = 850;
    if png.len() < 33
        || &png[..8] != b"\x89PNG\r\n\x1a\n"
        || &png[12..16] != b"IHDR"
        || png[16..20] != (WIDTH as u32).to_be_bytes()
        || png[20..24] != (HEIGHT as u32).to_be_bytes()
        || png[24..29] != [8, 2, 0, 0, 0]
    {
        return None;
    }
    let opts = DecoderOptions::new_safe()
        .set_max_width(WIDTH)
        .set_max_height(HEIGHT)
        .png_set_confirm_crc(true);
    let mut decoder = PngDecoder::new_with_options(ZCursor::new(png), opts);
    decoder.decode_headers().ok()?;
    if decoder.is_animated() || decoder.output_buffer_size() != Some(WIDTH * HEIGHT * 3) {
        return None;
    }
    let rgb = decoder.decode_raw().ok()?;
    if rgb.len() != WIDTH * HEIGHT * 3 {
        return None;
    }
    let white = |x: usize, y: usize| {
        let i = (y * WIDTH + x) * 3;
        rgb[i..i + 3] == [255; 3]
    };
    let (left, top, right) = if legend.axis { (0, 224, 67) } else { (95, 233, 193) };
    let mut title = Vec::new();
    for y in 196..top - 2 {
        for x in 0..210 {
            title.push(white(x, y) as u8)
        }
    }
    if format!("{:x}", Sha256::digest(&title)) != legend.ink {
        return None;
    }
    let columns: Vec<u16> = (left..right)
        .map(|x| (0..10).fold(0, |n, y| n | ((white(x, top + y) as u16) << y)))
        .collect();
    let label = number(&columns)?;
    let value = label.parse::<f64>().ok()?;
    (value.is_finite() && value > 0.).then_some((label, value))
}

#[test]
fn numeric_masks_are_data_dependent_and_fail_closed() {
    let mut sample = vec![
        4, 2, 1023, 0, 0, 512, 0, 0, 4, 2, 1023, 0, 0, 4, 2, 1023, 0, 0, 4, 2, 1023,
    ];
    assert_eq!(number(&sample).as_deref(), Some("1.111"));
    sample.splice(..3, [510, 513, 513, 513, 513, 510]);
    assert_eq!(number(&sample).as_deref(), Some("0.111"));
    sample[2] = 999;
    assert!(number(&sample).is_none());
    assert!(read(b"no data", &LEGENDS[0]).is_none());
}

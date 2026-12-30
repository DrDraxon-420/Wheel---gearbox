//! What has to be worked out to draw the tyre smoke in WingVIn's upscaler step (`native::smoke_wing`), without a game:
//! where the game keeps the address of its upscaler call, of what kind its pictures are, and whether a camera is theirs.

use ash::vk;

/// Where the program at `base` keeps the address of `function` from the DLL whose name starts with `dll` (lower case),
/// looked up in the table of what it imports. `read` fails on memory that is not there.
pub fn imported(read: impl Fn(usize, &mut [u8]) -> bool, base: usize, dll: &str, function: &str) -> Result<usize, String> {
    let u32_at = |at: usize| {
        let mut b = [0u8; 4];
        read(at, &mut b).then(|| u32::from_le_bytes(b) as usize).ok_or("the game's list of imports is not readable")
    };
    let name = |at: usize| -> String {
        let mut b = [0u8; 64];
        // near the end of the readable part a shorter piece will do
        if !read(at, &mut b) && !read(at, &mut b[..16]) {
            return String::new();
        }
        String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or_default()).into_owned()
    };
    let header = base + u32_at(base + 0x3C)?;
    if u32_at(header)? != 0x4550 || u32_at(header + 24)? & 0xFFFF != 0x20B {
        return Err("the game has no header of a 64-bit program".into());
    }
    let directories = header + 24 + 112;
    // (which directory, an entry's length, where in it: the names, the DLL, the addresses). 13: loaded when first used.
    for (which, long, names, module, addresses) in [(1, 20, 0, 12, 16), (13, 32, 16, 4, 12)] {
        let table = u32_at(directories + which * 8)?;
        for i in 0..if table == 0 { 0 } else { 512 } {
            let entry = base + table + i * long;
            let (module, addresses) = (u32_at(entry + module)?, u32_at(entry + addresses)?);
            if module == 0 || addresses == 0 {
                break;
            }
            if !name(base + module).to_ascii_lowercase().starts_with(dll) {
                continue;
            }
            let names = Some(u32_at(entry + names)?).filter(|n| *n != 0).unwrap_or(addresses);
            for k in 0..4096 {
                let (low, high) = (u32_at(base + names + k * 8)?, u32_at(base + names + k * 8 + 4)?);
                if (low, high) == (0, 0) {
                    break;
                }
                // the top bit: by number, without a name
                if high == 0 && name(base + low + 2) == function {
                    return Ok(base + addresses + k * 8);
                }
            }
        }
    }
    Err(format!("the game does not import {function}"))
}

/// The kinds of pictures (DXGI) that matter here, by their numbers.
const RGBA16F_LOOSE: u32 = 9;
const RGBA16F: u32 = 10;
const RG11B10F: u32 = 26;
const RGB9E5: u32 = 67;
const RENDER_TARGET: u32 = 1;
const DEPTH: u32 = 2;
const WRITTEN_BY_SHADERS: u32 = 4;

/// How WingVIn keeps the game's picture of the kind `dxgi`. It may hand over a steadied copy instead, which is always
/// 16 bit: that shows in the memory it takes, `bytes` for `pixels`. `None`: not a kind we know, so not to be written.
pub fn colour_format(dxgi: u32, flags: u32, renders_shared: bool, bytes: u64, pixels: u64) -> Option<vk::Format> {
    let wide = bytes >= pixels * 8;
    match dxgi {
        RGBA16F | RGBA16F_LOOSE => wide.then_some(vk::Format::R16G16B16A16_SFLOAT),
        RG11B10F | RGB9E5 if wide => Some(vk::Format::R16G16B16A16_SFLOAT),
        RG11B10F => Some(vk::Format::B10G11R11_UFLOAT_PACK32),
        RGB9E5 if !renders_shared && flags & (RENDER_TARGET | WRITTEN_BY_SHADERS) != 0 => Some(vk::Format::B10G11R11_UFLOAT_PACK32),
        RGB9E5 => Some(vk::Format::E5B9G9R9_UFLOAT_PACK32),
        _ => None,
    }
}

/// How WingVIn keeps the game's depth of the kind `dxgi`: as it is, or as a copy in plain numbers.
pub fn depth_format(dxgi: u32, flags: u32) -> vk::Format {
    match dxgi {
        19..=22 if flags & DEPTH != 0 => vk::Format::D32_SFLOAT_S8_UINT,
        39..=41 if flags & DEPTH != 0 => vk::Format::D32_SFLOAT,
        _ => vk::Format::R32_SFLOAT,
    }
}

/// Whether the game's camera record (near, far, vertical field of view in degrees, aspect) is the one of the picture its
/// upscaler call describes. The game's own call is less exact than jaxe's: its angle can be the horizontal one, and its
/// far distance a round one. So one of angle or near distance has to agree.
pub fn same_lens(lens: [f32; 4], planes: [f32; 2], fov: f32) -> bool {
    let close = |a: f32, b: f32| (a - b).abs() <= 5e-3 * a.abs().max(b.abs());
    let up = lens[2].to_radians();
    let across = 2.0 * ((up / 2.0).tan() * lens[3]).atan();
    let near = lens[0].min(lens[1]);
    close(up, fov) || close(across, fov) || planes.iter().any(|p| *p > 0.0 && close(near, *p))
}

/// What to say when smoke is wanted and none was drawn. `asked`: calls of the game's upscaler; `given`: pictures WingVIn
/// handed to us.
pub fn why_nothing(asked: u64, given: u64) -> Option<&'static str> {
    match (asked, given) {
        (_, 1..) if asked > 0 => None,
        (0, 0) => Some("the game has not upscaled a picture yet"),
        (0, _) => Some("WingVIn hands us its pictures, but the game's own upscaler call was not seen"),
        _ => Some("WingVIn's upscaler has to be FSR or DLSS: the others (built-in, XeSS, off) have no step to draw in"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A small program: `later`: its import is of the kind loaded when first used.
    pub(crate) fn program(later: bool) -> Vec<u8> {
        let mut m = vec![0u8; 0x1000];
        let mut put = |at: usize, v: &[u8]| m[at..at + v.len()].copy_from_slice(v);
        let n = |v: u32| v.to_le_bytes();
        put(0x3C, &n(0x80));
        put(0x80, &n(0x4550));
        put(0x98, &0x20Bu16.to_le_bytes());
        let directories = 0x98 + 112;
        if later {
            put(directories + 13 * 8, &n(0x300));
            put(0x304, &n(0x400));
            put(0x30C, &n(0x600));
            put(0x310, &n(0x500));
        } else {
            put(directories + 8, &n(0x300));
            for (i, (names, dll, addresses)) in [(0x700, 0x480, 0x800), (0x500, 0x400, 0x600)].into_iter().enumerate() {
                put(0x300 + i * 20, &n(names));
                put(0x30C + i * 20, &n(dll));
                put(0x310 + i * 20, &n(addresses));
            }
        }
        put(0x480, b"other.dll\0");
        put(0x700, &n(0x930)); // the other DLL has one of the same name
        put(0x400, b"amd_fidelityfx_loader_xbox.dll\0");
        put(0x500, &n(0x900));
        put(0x508, &0x8000_0000_0000_0007u64.to_le_bytes());
        put(0x510, &n(0x930));
        put(0x902, b"ffxQuery\0");
        put(0x932, b"ffxDispatch\0");
        m
    }

    #[test]
    fn the_games_upscaler_call_is_found_by_its_name() {
        const BASE: usize = 0x1_4000_0000;
        for later in [false, true] {
            let m = program(later);
            let read = |at: usize, b: &mut [u8]| m.get(at - BASE..at - BASE + b.len()).map(|p| b.copy_from_slice(p)).is_some();
            assert_eq!(imported(read, BASE, "amd_fidelityfx_loader", "ffxDispatch"), Ok(BASE + 0x610));
            assert!(imported(read, BASE, "amd_fidelityfx_loader", "ffxDispat").is_err());
            assert!(imported(read, BASE, "nvngx", "ffxDispatch").is_err());
        }
        assert!(imported(|_, _| false, BASE, "a", "b").is_err(), "nothing there");
    }

    /// A picture taken for another kind would come out as noise.
    #[test]
    fn a_picture_is_taken_for_the_kind_wingvin_keeps_it_in() {
        use vk::Format as F;
        let px = 2000 * 832;
        let colour = |dxgi, flags, shared, bytes| colour_format(dxgi, flags, shared, bytes, px).map(F::as_raw);
        let depth = |dxgi, flags| depth_format(dxgi, flags).as_raw();
        assert_eq!(colour(10, 5, true, px * 8), Some(F::R16G16B16A16_SFLOAT.as_raw()));
        assert_eq!(colour(10, 5, true, px * 4), None, "too small to be one");
        assert_eq!(colour(26, 5, true, px * 4 + 65536), Some(F::B10G11R11_UFLOAT_PACK32.as_raw()));
        assert_eq!(colour(26, 5, true, px * 8), Some(F::R16G16B16A16_SFLOAT.as_raw()), "a steadied copy");
        assert_eq!(colour(67, 1, true, px * 4), Some(F::E5B9G9R9_UFLOAT_PACK32.as_raw()));
        assert_eq!(colour(67, 1, false, px * 4), Some(F::B10G11R11_UFLOAT_PACK32.as_raw()));
        assert_eq!(colour(28, 1, true, px * 4), None);
        assert_eq!(depth(19, 2), F::D32_SFLOAT_S8_UINT.as_raw());
        assert_eq!(depth(39, 2), F::D32_SFLOAT.as_raw());
        assert_eq!(depth(39, 0), F::R32_SFLOAT.as_raw());
        assert_eq!(depth(41, 4), F::R32_SFLOAT.as_raw());
    }

    #[test]
    fn the_lens_of_a_phone_or_a_map_is_not_the_games() {
        let lens = [0.1, 7000.0, 50.0, 21.5 / 9.0];
        let up = 50f32.to_radians();
        let across = 2.0 * ((up / 2.0).tan() * lens[3]).atan();
        assert!(same_lens(lens, [7000.0, 0.1], up));
        assert!(same_lens(lens, [0.0, 0.0], across), "the angle across");
        assert!(same_lens(lens, [0.1, 10000.0], 1.9), "the near distance alone");
        assert!(!same_lens(lens, [0.5, 100.0], 0.3));
        assert!(!same_lens(lens, [0.0, 0.0], 0.0));
    }

    #[test]
    fn he_is_told_what_is_missing() {
        assert_eq!(why_nothing(100, 90), None);
        assert!(why_nothing(100, 0).is_some_and(|w| w.contains("FSR or DLSS")));
        assert!(why_nothing(0, 100).is_some_and(|w| w.contains("not seen")));
        assert!(why_nothing(0, 0).is_some());
    }
}

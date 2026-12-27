//! Printing the recovery key: the system print dialog, then GDI straight to the printer.
//! No file is written; "print to file" is hidden. A printer driver that saves files
//! asks the person where, which is their choice.

use std::io;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteDC, DeleteObject, GetDeviceCaps, SelectObject, SetBkMode, SetTextColor,
    TextOutW, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, FF_DONTCARE, FIXED_PITCH, FW_NORMAL,
    FW_SEMIBOLD, HDC, HFONT, LOGPIXELSY, OUT_DEFAULT_PRECIS, PROOF_QUALITY, TRANSPARENT,
    VARIABLE_PITCH,
};
use windows::Win32::Storage::Xps::{AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, PrintDlgW, PD_HIDEPRINTTOFILE, PD_NOPAGENUMS, PD_NOSELECTION,
    PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW,
};
use zeroize::Zeroizing;

const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Eight groups of four Crockford base32 characters, as the UI shows them.
pub fn valid(groups: &[String]) -> bool {
    groups.len() == 8
        && groups
            .iter()
            .all(|g| g.len() == 4 && g.chars().all(|c| ALPHABET.contains(c)))
}

/// What goes on the page, top to bottom: (points, monospace, text).
pub fn lines(groups: &[String]) -> Vec<(i32, bool, Zeroizing<String>)> {
    let text = |s: &str| Zeroizing::new(s.to_owned());
    vec![
        (20, false, text("Obskure recovery key")),
        (
            11,
            false,
            text("With your master password it opens your vault on a new computer or after losing your phone."),
        ),
        (26, true, Zeroizing::new(groups[..4].join("  "))),
        (26, true, Zeroizing::new(groups[4..].join("  "))),
        (11, false, text("Keep it somewhere safe, away from this computer.")),
    ]
}

/// Draws the page on any device context. `dpi` is its vertical resolution.
pub fn draw(hdc: HDC, groups: &[String], dpi: i32) {
    let px = |pt: i32| pt * dpi / 72;
    let margin = dpi;
    let mut y = margin;
    // SAFETY: a valid DC; every font made here is deselected and deleted before return.
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0));
        for (pt, mono, text) in lines(groups) {
            let font = font(px(pt), mono);
            let old = SelectObject(hdc, font.into());
            let wide: Zeroizing<Vec<u16>> = Zeroizing::new(text.encode_utf16().collect());
            let _ = TextOutW(hdc, margin, y, &wide);
            SelectObject(hdc, old);
            let _ = DeleteObject(font.into());
            y += px(pt) * if mono { 2 } else { 3 } / 2 + px(6);
        }
    }
}

fn font(height: i32, mono: bool) -> HFONT {
    let (face, weight, pitch) = if mono {
        (w!("Consolas"), FW_NORMAL, FIXED_PITCH)
    } else {
        (w!("Segoe UI"), FW_SEMIBOLD, VARIABLE_PITCH)
    };
    // SAFETY: plain values and a static face name.
    unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            weight.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            PROOF_QUALITY,
            (pitch.0 | FF_DONTCARE.0) as u32,
            face,
        )
    }
}

/// Shows the print dialog owned by `owner` and prints. False when cancelled.
pub fn print(owner: isize, groups: &[String]) -> io::Result<bool> {
    let mut dialog = PRINTDLGW {
        lStructSize: std::mem::size_of::<PRINTDLGW>() as u32,
        hwndOwner: HWND(owner as _),
        Flags: PD_RETURNDC
            | PD_NOPAGENUMS
            | PD_NOSELECTION
            | PD_HIDEPRINTTOFILE
            | PD_USEDEVMODECOPIESANDCOLLATE,
        nCopies: 1,
        ..Default::default()
    };
    // SAFETY: `dialog` is initialised with its size; the dialog fills in the handles.
    let chosen = unsafe { PrintDlgW(&mut dialog) }.as_bool();
    free(dialog.hDevMode);
    free(dialog.hDevNames);
    if !chosen {
        // SAFETY: reads the dialog's last error; zero means cancelled.
        return match unsafe { CommDlgExtendedError() }.0 {
            0 => Ok(false),
            code => Err(io::Error::other(format!("print dialog failed: {code}"))),
        };
    }
    let hdc = dialog.hDC;
    let result = print_on(hdc, groups);
    // SAFETY: the DC the dialog created for us.
    let _ = unsafe { DeleteDC(hdc) };
    result.map(|()| true)
}

fn print_on(hdc: HDC, groups: &[String]) -> io::Result<()> {
    let doc = DOCINFOW {
        cbSize: std::mem::size_of::<DOCINFOW>() as i32,
        lpszDocName: w!("Obskure recovery key"),
        lpszOutput: PCWSTR::null(),
        ..Default::default()
    };
    // SAFETY: a printer DC; the document is ended or aborted on every path.
    unsafe {
        if StartDocW(hdc, &doc) <= 0 {
            return Err(io::Error::last_os_error());
        }
        if StartPage(hdc) <= 0 {
            AbortDoc(hdc);
            return Err(io::Error::last_os_error());
        }
        draw(hdc, groups, GetDeviceCaps(Some(hdc), LOGPIXELSY));
        if EndPage(hdc) <= 0 {
            AbortDoc(hdc);
            return Err(io::Error::last_os_error());
        }
        if EndDoc(hdc) <= 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn free(mem: HGLOBAL) {
    if !mem.is_invalid() {
        // SAFETY: a handle the print dialog allocated for us.
        let _ = unsafe { GlobalFree(Some(mem)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, PatBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, WHITENESS,
    };

    fn groups() -> Vec<String> {
        "ABCD EFGH JKMN PQRS TVWX YZ01 2345 6789"
            .split(' ')
            .map(String::from)
            .collect()
    }

    #[test]
    fn only_eight_crockford_groups() {
        assert!(valid(&groups()));
        let mut bad = groups();
        bad[0] = "ABCI".into();
        assert!(!valid(&bad), "I is not Crockford");
        assert!(!valid(&groups()[..7]));
        let mut lower = groups();
        lower[1] = "efgh".into();
        assert!(!valid(&lower));
        assert_eq!(lines(&groups())[2].2.as_str(), "ABCD  EFGH  JKMN  PQRS");
    }

    /// Draws onto a bitmap the size of a letter page at 100 dpi and checks ink landed
    /// inside the margins, as a printer would receive it.
    #[test]
    fn draws_a_page() {
        let (w, h) = (850i32, 1100i32);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bmp =
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old = SelectObject(dc, bmp.into());
            PatBlt(dc, 0, 0, w, h, WHITENESS).unwrap();
            draw(dc, &groups(), 100);
            let pixels = std::slice::from_raw_parts(bits as *const u32, (w * h) as usize);
            let dark: Vec<(i32, i32)> = pixels
                .iter()
                .enumerate()
                .filter(|(_, p)| **p & 0x00ff_ffff < 0x0040_4040)
                .map(|(i, _)| (i as i32 % w, i as i32 / w))
                .collect();
            SelectObject(dc, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            assert!(dark.len() > 2_000, "ink: {}", dark.len());
            assert!(
                dark.iter().all(|(x, y)| *x >= 95 && *y >= 95),
                "inside the margin"
            );
        }
    }
}

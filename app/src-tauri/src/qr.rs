//! An authenticator or phone QR code as the UI draws it: one string of 0 and 1 per row, dark
//! modules as 1, no quiet zone.

use qrcode::{Color, EcLevel, QrCode};
use zeroize::Zeroizing;

/// The rows carry the secret, so they wipe themselves.
pub fn rows(text: &str) -> Option<Vec<Zeroizing<String>>> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    Some(
        colors
            .chunks(width)
            .map(|row| {
                Zeroizing::new(
                    row.iter()
                        .map(|c| if *c == Color::Dark { '1' } else { '0' })
                        .collect(),
                )
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_matrix_with_finder_patterns() {
        let uri = "otpauth://totp/Obskure:vault?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&issuer=Obskure&algorithm=SHA1&digits=6&period=30";
        let rows = rows(uri).unwrap();
        let n = rows.len();
        assert!(n >= 21 && (n - 21).is_multiple_of(4), "a QR size: {n}");
        assert!(rows
            .iter()
            .all(|r| r.len() == n && r.chars().all(|c| c == '0' || c == '1')));
        // Each corner but the bottom right starts with a 7x7 finder: a dark ring.
        assert_eq!(&rows[0][..7], "1111111");
        assert_eq!(&rows[0][n - 7..], "1111111");
        assert_eq!(&rows[n - 1][..7], "1111111");
        assert_eq!(&rows[1][..7], "1000001");
        assert_eq!(&rows[3][..7], "1011101");
    }
}

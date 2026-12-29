//! Colori e forme di Palantir, presi dall'icona. Le regole d'uso sono in IDENTITA.html:
//! se cambia uno dei due, va cambiato anche l'altro.
use crate::gfx::*;

// La sfera: blu notte. Il fondo dietro le foto è quasi neutro, per non falsarne i colori.
pub const NIGHT: Color = rgb(0x0f1014);
pub const BAR: Color = rgb(0x161822);
pub const SIDE: Color = rgb(0x141620);
pub const SHEET: Color = rgb(0x1b1e2a);
pub const PANEL: Color = rgb(0x232736);

// L'occhio: fuoco. EMBER è il colore d'accento, gli altri due servono solo alle sfumature.
pub const FLAME: Color = rgb(0xe85208);
pub const EMBER: Color = rgb(0xffa030);
pub const GLOW: Color = rgb(0xffe28c);
/// Scritte sopra il colore d'accento: il nero della pupilla.
pub const INK: Color = rgb(0x1a0e06);

// Il vetro: riflesso azzurro sul bordo.
pub const GLASS: Color = rgb(0x82a5ff);
pub const LINE: Color = rgba(0x9fb4ff, 0.13);

pub const TEXT: Color = rgb(0xf7f4ef);
pub const DIM: Color = rgba(0xf7f4ef, 0.64);
pub const FAINT: Color = rgba(0xf7f4ef, 0.38);
pub const HOVER: Color = rgba(0xb4c4ff, 0.10);

/// Avvisi di errore: rosa caldo, leggibile sul blu notte.
pub const ALERT: Color = rgb(0xff99a4);

/// Dalla fiamma (0) al bagliore (1), passando per la brace.
pub fn fire(t: f32) -> Color {
    if t < 0.5 { FLAME.mix(EMBER, t * 2.0) } else { EMBER.mix(GLOW, t * 2.0 - 1.0) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn same_as_identity_file() {
        let doc = include_str!("../IDENTITA.html");
        let me = include_str!("theme.rs").split("#[cfg(test)]").next().unwrap();
        let hex: Vec<&str> = me.split("Color = rgb(0x").skip(1).map(|s| &s[..6]).collect();
        assert!(hex.len() >= 11);
        for h in hex {
            assert!(doc.contains(&format!("#{h}")), "#{h} manca in IDENTITA.html");
        }
    }
}

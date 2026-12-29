# Componenti di terze parti

- **libmpv** (`libmpv-2.dll`), licenza LGPL 2.1 o successiva. È una libreria separata, caricata
  solo per i formati che Windows non sa riprodurre, e può essere sostituita o cancellata.
  Sorgenti: <https://github.com/mpv-player/mpv>. Compilazione: <https://github.com/zhongfly/mpv-winbuild>.
- **rawler**, licenza LGPL 2.1, per sviluppare i RAW senza anteprima. Sorgenti: <https://crates.io/crates/rawler>.
  Il codice di Palantir è pubblico: chiunque può ricompilarlo con una versione modificata della libreria.
- **Altre librerie Rust** elencate in `Cargo.lock`, con licenze MIT, Apache 2.0 o compatibili.

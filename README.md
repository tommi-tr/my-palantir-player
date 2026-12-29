# Palantir

Visualizzatore universale per Windows 10/11, scritto in Rust: apri un file e scorri tutta la cartella
senza mai chiudere la finestra. Immagini (anche RAW, HEIC, PSD, SVG), video, audio, PDF, Word, Excel,
PowerPoint, testo. In inglese e in italiano: la lingua si sceglie nelle impostazioni.

**[Scarica l'ultima versione](https://github.com/tommi-tr/my-palantir-player/releases/latest)**: `Palantir-Setup.exe` installa,
`Palantir-portatile.exe` si usa senza installare.

Dentro il programma, `F1` mostra tutte le scorciatoie.

## Com'è fatto

| Cosa | Con che cosa |
|---|---|
| Finestra e grafica | Win32, Direct2D, DirectWrite (`window.rs`, `gfx.rs`, `ui.rs`, `draw.rs`) |
| Immagini | codec di Windows, poi decoder in Rust (`decode.rs`, `extra.rs`) |
| Video e audio | Media Foundation, con libmpv di riserva (`media.rs`) |
| PDF | motore PDF di Windows (`pdf.rs`) |
| Documenti | impaginazione propria (`office/`) o gestori di anteprima di Windows (`preview.rs`) |
| Precaricamento | `loader.rs` |
| Cestino, spostamenti, rotazioni salvate | `fileops.rs`, `rotate.rs` |
| Testi nelle due lingue | `lang.rs` |

Colori, forme e tono seguono [IDENTITA.html](IDENTITA.html), ricavata dall'icona (`theme.rs`).

## Compilare e pubblicare

`cargo build --release` su Windows. Ogni push viene compilato e provato da GitHub Actions.
`tools/formati.ps1` apre un campione di ogni formato che l'installer dichiara a Windows: chi ne aggiunge uno
all'installer aggiunge anche il suo campione (`tools/make_campioni.py`).

Per pubblicare una versione basta cambiare `version` in `Cargo.toml` (senza `-dev`): il programma
già installato la troverà da Impostazioni → Cerca aggiornamenti.

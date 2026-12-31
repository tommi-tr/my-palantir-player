//! Tutti i testi del programma, in inglese e in italiano, e il modo di scrivere numeri e date.
//! Ogni testo che si legge sta qui: un controllo automatico (in fondo) segnala quelli mancanti
//! e quelli scritti per sbaglio negli altri file.
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Lang {
    En,
    It,
}

static NOW: AtomicU8 = AtomicU8::new(0);

pub fn set(l: Lang) {
    NOW.store(l as u8, Ordering::Relaxed);
}

pub fn now() -> Lang {
    if NOW.load(Ordering::Relaxed) == Lang::It as u8 { Lang::It } else { Lang::En }
}

/// Un testo nelle due lingue. Si usa come una `&str`: vale quella della lingua scelta in quel momento.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Text {
    en: &'static str,
    it: &'static str,
}

impl Text {
    pub fn s(self) -> &'static str {
        match now() {
            Lang::En => self.en,
            Lang::It => self.it,
        }
    }

    /// Mette i valori al posto di {0}, {1}…
    pub fn with(self, v: &[&str]) -> String {
        let mut o = String::new();
        let mut rest = self.s();
        while let Some(i) = rest.find('{') {
            o.push_str(&rest[..i]);
            let n = rest[i + 1..i + 2].parse::<usize>().unwrap_or(0);
            o.push_str(v.get(n).unwrap_or(&""));
            rest = &rest[i + 3..];
        }
        o + rest
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        self.s()
    }
}

impl From<Text> for String {
    fn from(t: Text) -> String {
        t.s().into()
    }
}

macro_rules! texts {
    ($($(#[$m:meta])* $id:ident: $en:literal, $it:literal;)*) => {
        $($(#[$m])* pub const $id: Text = Text { en: $en, it: $it };)*
        #[cfg(test)]
        const ALL: &[(&str, Text)] = &[$((stringify!($id), $id)),*];
    };
}

texts! {
    // ---------------------------------------------------------------- finestra e barra in alto
    MINIMIZE: "Minimize", "Riduci a icona";
    RESTORE: "Restore", "Ripristina";
    MAXIMIZE: "Maximize", "Ingrandisci";
    CLOSE: "Close", "Chiudi";
    SETTINGS: "Settings", "Impostazioni";
    OPEN_WITH: "Open with", "Apri con";
    HIDE_TYPE: "{0} files. Click: hide. Double-click: only this", "{0} file. Clic: nascondi. Doppio clic: solo questo";
    SHOW_TYPE: "{0} files. Click: show. Double-click: only this", "{0} file. Clic: mostra. Doppio clic: solo questo";
    ALL_TYPES: "Select all (A)", "Seleziona tutti (A)";
    NO_TYPES: "Deselect all", "Deseleziona tutti";
    MEDIA_ONLY: "Photos and videos only (V)", "Solo foto e video (V)";
    MEDIA_ALL: "Show everything again (V)", "Mostra di nuovo tutto (V)";

    // ---------------------------------------------------------------- barra in basso
    FULLSCREEN: "Full screen (F)", "Schermo intero (F)";
    INFO_TIP: "Information (I)", "Informazioni (I)";
    ROTATE: "Rotate (R)", "Ruota (R)";
    ZOOM_TIP: "Fit (0), actual size (1), Ctrl + wheel", "Adatta (0), dimensioni reali (1), Ctrl + rotella";
    OF: "{0} of {1}", "{0} di {1}";
    REVEAL: "Show in folder (Ctrl+E)", "Mostra nella cartella (Ctrl+E)";
    EDIT_PATH: "Click to rename or move (F2)", "Clic per rinominare o spostare (F2)";
    EDIT_HINT: "Enter: confirm    Esc: cancel", "Invio: conferma    Esc: annulla";
    LIGHT_ON: "Light version: shown at {0} × {1}. Click: full resolution", "Versione leggera: mostrato a {0} × {1}. Clic: piena risoluzione";
    LIGHT_OFF: "Full resolution. Click: light version", "Piena risoluzione. Clic: versione leggera";

    // ---------------------------------------------------------------- comandi sul contenuto
    PREV_PAGE: "Previous page (PgUp)", "Pagina precedente (Pag↑)";
    NEXT_PAGE: "Next page (PgDn)", "Pagina successiva (Pag↓)";
    PAUSE: "Pause (Space)", "Pausa (Spazio)";
    PLAY: "Play (Space)", "Riproduci (Spazio)";
    LOOP: "Repeat (L)", "Ripeti (L)";
    VOLUME_TIP: "Volume (wheel, ↑ ↓), mute (M)", "Volume (rotella, ↑ ↓), muto (M)";
    SPEED_TIP: "Speed (wheel, or , and .)", "Velocità (rotella, oppure , e .)";

    // ---------------------------------------------------------------- schermata iniziale e messaggi al centro
    START: "Open a file, or drop it here.", "Apri un file, oppure trascinalo qui.";
    OPEN_FILE: "Open a file", "Apri un file";
    NO_TYPE_ON: "No file type selected", "Nessun tipo di file selezionato";
    NO_TYPE_ON_SUB: "Turn at least one type back on from the boxes above.", "Riaccendi almeno un formato dai riquadri in alto.";
    SHOW_ALL: "Show everything", "Mostra tutto";
    EMPTY_FOLDER: "This folder is empty", "Questa cartella è vuota";
    EMPTY_FOLDER_SUB: "There are no files Palantir can show.", "Non ci sono file che Palantir sappia mostrare.";
    NO_PREVIEW: "No preview for this type of file.\nUse \"Open with\" to open it in another program.", "Nessuna anteprima per questo tipo di file.\nUsa \"Apri con\" per aprirlo con un altro programma.";
    TRY_OTHER: "{0}\nYou can try opening it in another program from \"Open with\".", "{0}\nPuoi provare ad aprirlo con un altro programma da \"Apri con\".";
    TEXT_CUT: "[…] The file goes on: only the first part is shown here.", "[…] Il file continua: qui ne è mostrata la prima parte.";

    // ---------------------------------------------------------------- avvisi
    NOT_FOUND: "File not found", "File non trovato";
    NO_MEDIA_HERE: "There are no photos or videos here", "Qui non ci sono foto né video";
    MUTED: "Sound off", "Audio disattivato";
    VOLUME: "Volume {0}%", "Volume {0}%";
    SPEED: "Speed {0}×", "Velocità {0}×";
    LOOP_ON: "Repeat on", "Ripetizione attiva";
    LOOP_OFF: "Repeat off", "Ripetizione disattivata";
    COPIED: "File copied", "File copiato";
    COPY_FAILED: "The file wasn't copied. Try again", "File non copiato. Riprova";
    OPENING: "Opening with {0}…", "Apro con {0}…";
    OPEN_FAILED: "{0} didn't start. It may have been moved or removed", "{0} non si è avviato. Forse è stato spostato o rimosso";

    // ---------------------------------------------------------------- operazioni sui file
    TRASHED: "In the Recycle Bin. Ctrl+Z to restore", "Nel cestino. Ctrl+Z per ripristinare";
    RESTORED: "File restored", "File ripristinato";
    RENAMED: "File renamed. Ctrl+Z to undo", "File rinominato. Ctrl+Z per annullare";
    MOVED: "Moved to {0}. Ctrl+Z to undo", "Spostato in {0}. Ctrl+Z per annullare";
    MOVED_BACK: "Name and folder as before", "Nome e cartella come prima";
    ROTATION_SAVED: "Rotation saved", "Rotazione salvata";
    ROTATION_UNDONE: "Turned back as it was", "Rimesso com'era";
    NOTHING_TO_UNDO: "Nothing to undo", "Niente da annullare";
    E_IN_USE: "Another program is using this file. Close it there and try again", "Un altro programma sta usando questo file. Chiudilo lì e riprova";
    E_DENIED: "Windows doesn't allow changes to this file or folder", "Windows non permette di modificare questo file o questa cartella";
    E_GONE: "This file is no longer here", "Questo file non c'è più";
    E_EXISTS: "There is already a file with this name there. Choose another name", "Lì c'è già un file con questo nome. Scegline un altro";
    E_NO_FOLDER: "This folder doesn't exist. Check the path", "Questa cartella non esiste. Controlla il percorso";
    E_BAD_NAME: "A name can't contain < > : \" / | ? *", "Un nome non può contenere < > : \" / | ? *";
    E_NO_NAME: "Type a name for the file", "Scrivi un nome per il file";
    E_FULL: "There isn't enough space there", "Lì non c'è abbastanza spazio";
    E_MOVE: "The file wasn't moved. Check the path and try again", "Il file non è stato spostato. Controlla il percorso e riprova";
    E_NO_BIN: "There is no Recycle Bin here: the file wasn't deleted", "Qui non c'è il cestino: il file non è stato eliminato";
    E_TRASH: "The file wasn't deleted. Try again", "Il file non è stato eliminato. Riprova";
    E_BIN_EMPTIED: "This file is no longer in the Recycle Bin", "Questo file non è più nel cestino";
    E_ROTATE_FORMAT: "Rotated on screen only: this format can't be saved without losing quality", "Rotazione solo a schermo: questo formato non si può salvare senza perdere qualità";
    E_ROTATE: "Rotated on screen only: it couldn't be saved, the file is untouched", "Rotazione solo a schermo: non è stato possibile salvarla, il file è intatto";

    // ---------------------------------------------------------------- errori di lettura
    E_CODEC: "Windows doesn't have the codecs to play this file.", "Windows non ha i codec per riprodurre questo file.";
    E_MEDIA: "This file is damaged or uses a format I don't recognize.", "Questo file è danneggiato o usa un formato che non riconosco.";
    E_IMAGE: "This image is damaged or uses a format I don't recognize.", "Questa immagine è danneggiata o usa un formato che non riconosco.";
    E_SVG: "This SVG drawing is damaged.", "Questo disegno SVG è danneggiato.";
    E_VRAM: "The graphics card is out of memory. Close a few programs and try again.", "La memoria della scheda video è piena. Chiudi qualche programma e riprova.";
    E_DAMAGED: "This file is damaged and can't be shown.", "Questo file è danneggiato e non può essere mostrato.";
    E_READ: "This file can't be read. It may have been moved, or another program is using it.", "Questo file non si riesce a leggere. Forse è stato spostato o lo sta usando un altro programma.";
    E_NONE: "No preview for this type of file.", "Nessuna anteprima per questo tipo di file.";
    E_PDF_LOCKED: "This PDF is protected by a password.", "Questo PDF è protetto da password.";
    E_PDF: "This PDF can't be read: it may be damaged.", "Questo PDF non si riesce a leggere: forse è danneggiato.";
    E_PDF_PAGE: "This page can't be drawn: it may be damaged.", "Questa pagina non si riesce a disegnare: forse è danneggiata.";
    E_DOC_LOCKED: "This document is protected by a password.", "Questo documento è protetto da password.";
    E_DOC_BAD: "This document is damaged or protected by a password.", "Questo documento è danneggiato o protetto da password.";
    E_DOC: "This document can't be read.", "Questo documento non si riesce a leggere.";
    E_SHEET_BAD: "This spreadsheet is damaged or protected by a password.", "Questo foglio di calcolo è danneggiato o protetto da password.";
    E_SHEET_EMPTY: "This spreadsheet is empty.", "Questo foglio di calcolo è vuoto.";
    E_SLIDES: "This presentation can't be read.", "Questa presentazione non si riesce a leggere.";
    E_SLIDES_EMPTY: "This presentation is empty.", "Questa presentazione è vuota.";
    E_SLIDES_TEXT: "This presentation has no readable text.", "Questa presentazione non contiene testo leggibile.";
    E_START: "Palantir can't start. Restart the computer and try again.", "Palantir non riesce ad avviarsi. Riavvia il computer e riprova.";
    CHART: "Chart", "Grafico";
    OBJECT: "Object", "Oggetto";
    TRUE: "TRUE", "VERO";
    FALSE: "FALSE", "FALSO";

    // ---------------------------------------------------------------- menu "Apri con"
    VIEW: "View", "Visualizza";
    EDIT: "Edit", "Modifica";
    SEARCHING_APPS: "Looking for programs…", "Cerco i programmi…";
    NO_APPS: "No programs found", "Nessun programma trovato";
    OTHER_APP: "Choose another program…", "Scegli un altro programma…";
    SHOW_IN_FOLDER: "Show in folder", "Mostra nella cartella";
    FILTER_ALL: "All supported formats", "Tutti i formati supportati";
    FILTER_ANY: "All files", "Tutti i file";

    // ---------------------------------------------------------------- pannello informazioni
    INFO: "Information", "Informazioni";
    CLOSE_INFO: "Close (I)", "Chiudi (I)";
    I_NAME: "Name", "Nome";
    I_TYPE: "Type", "Tipo";
    I_DIMS: "Dimensions", "Dimensioni";
    I_DIMS_V: "{0} × {1} pixels", "{0} × {1} pixel";
    I_RATIO: "Aspect ratio", "Proporzioni";
    I_PAGES: "Pages", "Pagine";
    I_LINES: "Lines", "Righe";
    I_ENCODING: "Encoding", "Codifica";
    I_SIZE: "Size", "Peso";
    I_SIZE_V: "{0} ({1} bytes)", "{0} ({1} byte)";
    I_MODIFIED: "Modified", "Modificato";
    I_CREATED: "Created", "Creato";
    I_PLAYER: "Played by", "Riproduzione";
    I_FOLDER: "Folder", "Cartella";
    I_TAKEN: "Date taken", "Data dello scatto";
    I_MAKER: "Camera maker", "Marca fotocamera";
    I_CAMERA: "Camera model", "Modello fotocamera";
    I_LENS: "Lens", "Obiettivo";
    I_APERTURE: "Aperture", "Apertura";
    I_EXPOSURE: "Exposure time", "Tempo di esposizione";
    I_ISO: "ISO", "ISO";
    I_FOCAL: "Focal length", "Lunghezza focale";
    I_BIAS: "Exposure compensation", "Compensazione";
    I_FLASH: "Flash", "Flash";
    FLASH_ON: "Fired", "Scattato";
    FLASH_OFF: "Didn't fire", "Non scattato";
    I_DEPTH: "Bit depth", "Profondità in bit";
    I_DPI: "Resolution", "Risoluzione";
    I_APP: "Program", "Programma";
    I_AUTHORS: "Authors", "Autori";
    I_COPYRIGHT: "Copyright", "Copyright";
    I_TITLE: "Title", "Titolo";
    I_ARTIST: "Artist", "Artista";
    I_ALBUM: "Album", "Album";
    I_YEAR: "Year", "Anno";
    I_GENRE: "Genre", "Genere";
    I_LENGTH: "Length", "Durata";
    I_FPS: "Frames per second", "Fotogrammi al secondo";
    I_BITRATE: "Bit rate", "Velocità in bit";
    I_AUDIO_BITRATE: "Audio bit rate", "Velocità in bit audio";
    I_SAMPLE: "Sample rate", "Campionamento";
    I_CHANNELS: "Channels", "Canali";
    I_ENCODED: "Date recorded", "Data di ripresa";
    I_LAST_AUTHOR: "Last modified by", "Ultima modifica di";
    I_SLIDES: "Slides", "Diapositive";
    I_WORDS: "Words", "Parole";
    I_DOC_CREATED: "Document created", "Documento creato";

    // ---------------------------------------------------------------- impostazioni
    CLOSE_ESC: "Close (Esc)", "Chiudi (Esc)";
    BACK: "Back to settings", "Torna alle impostazioni";
    S_NAV: "Browsing", "Navigazione";
    S_WHEEL: "Files per wheel notch", "File per ogni scatto della rotella";
    S_WHEEL_SUB: "Arrow keys and on-screen arrows always move by one", "Le frecce e i triangolini si spostano sempre di uno";
    S_SORT: "Sort by", "Ordina per";
    SORT_NAME: "Name", "Nome";
    SORT_DATE: "Date", "Data";
    SORT_SIZE: "Size", "Peso";
    SORT_TYPE: "Type", "Tipo";
    S_REVERSE: "Reverse order", "Ordine inverso";
    S_WRAP: "After the last file, go back to the first", "Dall'ultimo file torna al primo";
    S_HIDDEN: "Show hidden files", "Mostra i file nascosti";
    S_OTHER: "Also show files without a preview", "Mostra anche i file senza anteprima";
    S_OTHER_SUB: "Archives, programs and other formats: you see icon and details", "Archivi, programmi e altri formati: si vedono icona e dati";
    S_VIEW: "Display", "Visualizzazione";
    S_BACKDROP: "Background", "Sfondo";
    BG_DARK: "Dark", "Scuro";
    BG_BLACK: "Black", "Nero";
    BG_GRAY: "Gray", "Grigio";
    S_COLOR: "Color", "Colore";
    S_COLOR_SUB: "The fire of the icon, or the color chosen in Windows", "Il fuoco dell'icona, oppure il colore scelto in Windows";
    COLOR_FIRE: "Fire", "Fuoco";
    S_UPSCALE: "Enlarge small images", "Ingrandisci le immagini piccole";
    S_UPSCALE_SUB: "They fill the window even if they lose sharpness", "Riempiono la finestra anche se perdono nitidezza";
    S_KEEP_ZOOM: "Keep the zoom when changing file", "Mantieni lo zoom cambiando file";
    S_KEEP_ZOOM_SUB: "Handy for comparing similar shots", "Utile per confrontare scatti simili";
    S_ROTATION: "Save rotated photos and videos", "Salva le foto e i video ruotati";
    S_ROTATION_SUB: "Without losing quality. Off: they only turn on screen", "Senza perdere qualità. Spento: girano solo a schermo";
    S_MEDIA: "Video and audio", "Video e audio";
    S_LIGHT: "Videos larger than the screen (4K…)", "Video più grandi dello schermo (4K…)";
    S_LIGHT_SUB: "Light: at screen resolution, smoother", "Leggera: alla risoluzione dello schermo, più fluida";
    LIGHT: "Light", "Leggera";
    FULL: "Full", "Piena";
    S_PLAY_VIDEO: "Start videos right away", "Avvia subito i video";
    S_PLAY_AUDIO: "Start audio right away", "Avvia subito l'audio";
    S_AUTOHIDE: "Hide the controls during videos", "Nascondi i comandi durante il video";
    S_DOCS: "Documents", "Documenti";
    S_OFFICE: "Use the Microsoft Office preview", "Usa l'anteprima di Microsoft Office";
    S_OFFICE_SUB: "More faithful but slower; needs Office installed", "Più fedele ma più lenta; richiede Office installato";
    S_APP: "Program", "Programma";
    CHECK_UPDATES: "Check for updates", "Cerca aggiornamenti";
    CHECKING: "Checking…", "Controllo in corso…";
    UP_TO_DATE: "You have the latest version", "Hai l'ultima versione";
    CHECK_AGAIN: "Check again", "Ricontrolla";
    AVAILABLE: "Version {0} is available", "Disponibile la {0}";
    UPDATE: "Update", "Aggiorna";
    DOWNLOADING: "Downloading the update: {0}%", "Scarico l'aggiornamento: {0}%";
    RETRY: "Try again", "Riprova";
    INSTALLING: "Starting the installation…", "Avvio l'installazione…";
    S_AUTO_UPDATE: "Check for updates at startup", "Controlla gli aggiornamenti all'avvio";
    S_DEFAULT: "Default program", "Programma predefinito";
    S_DEFAULT_SUB: "Windows asks you to choose it in its own settings", "Windows chiede di sceglierlo dalle sue impostazioni";
    SET_DEFAULT: "Choose", "Imposta";
    SHORTCUTS: "Keyboard shortcuts", "Scorciatoie da tastiera";
    SHOW: "Show", "Mostra";
    U_NET: "GitHub can't be reached. Check the connection and try again.", "GitHub non è raggiungibile. Controlla la connessione e riprova.";
    U_REPLY: "GitHub sent an unexpected reply. Try again later.", "GitHub ha dato una risposta inattesa. Riprova più tardi.";
    U_NO_HASH: "The published version can't be verified, so it wasn't installed. Try again later.", "La versione pubblicata non si può verificare, quindi non è stata installata. Riprova più tardi.";
    U_DAMAGED: "The downloaded file is damaged, so it wasn't installed. Try again.", "Il file scaricato è danneggiato, quindi non è stato installato. Riprova.";
    U_WRITE: "The update couldn't be saved or started. Check the free disk space and try again.", "L'aggiornamento non si è potuto salvare o avviare. Controlla lo spazio libero sul disco e riprova.";

    // ---------------------------------------------------------------- scorciatoie
    K_WHEEL: "Wheel", "Rotella";
    K_CTRL_WHEEL: "Ctrl + wheel", "Ctrl + rotella";
    K_WHEEL_VOLUME: "Wheel on volume", "Rotella sul volume";
    K_WHEEL_SPEED: "Wheel on 1×", "Rotella su 1×";
    K_SHIFT_WHEEL: "Shift + wheel", "Maiusc + rotella";
    K_SPACE: "Space", "Spazio";
    K_HOME_END: "Home   End", "Home   Fine";
    K_PAGES: "PgUp PgDn", "Pag↑ Pag↓";
    K_SHIFT_ARROWS: "Shift + ← →", "Maiusc + ← →";
    K_DOUBLE: "Double-click", "Doppio clic";
    K_FULL: "F   F11", "F   F11";
    K_ENTER: "Enter", "Invio";
    K_DELETE: "Del", "Canc";
    D_STEP: "Previous / next file", "File precedente / successivo";
    D_WHEEL: "Previous / next file (choose how many in the settings)", "File precedente / successivo (quanti, si sceglie nelle impostazioni)";
    D_ZOOM: "Zoom", "Zoom";
    D_VOLUME: "Volume up / down", "Alza / abbassa il volume";
    D_WHEEL_SPEED: "Play faster / slower", "Riproduzione più veloce / più lenta";
    D_SHIFT_WHEEL: "Pages of a document, lines of a text", "Pagine di un documento, righe di un testo";
    D_SPACE: "Play / pause (video, audio, GIF)", "Riproduci / pausa (video, audio, GIF)";
    D_HOME_END: "First / last file", "Primo / ultimo file";
    D_PAGES: "Page of the document, or jump several files", "Pagina del documento, oppure salto di più file";
    D_ARROWS: "Volume, page or text scrolling", "Volume, pagina o scorrimento del testo";
    D_SEEK5: "Back / forward 5 seconds", "Indietro / avanti di 5 secondi";
    D_SEEK30: "Back / forward 30 seconds", "Indietro / avanti di 30 secondi";
    D_SPEED: "Play slower / faster", "Riproduzione più lenta / più veloce";
    D_MUTE: "Mute", "Muto";
    D_LOOP: "Repeat the video or the song", "Ripeti il video o il brano";
    D_PLUS: "Zoom in / out", "Ingrandisci / riduci";
    D_FIT: "Fit to window", "Adatta alla finestra";
    D_ACTUAL: "Actual size (100%)", "Dimensioni reali (100%)";
    D_DOUBLE: "Actual size; full screen for videos", "Dimensioni reali; schermo intero per i video";
    D_ROTATE: "Rotate and save photo or video (Shift: the other way)", "Ruota e salva foto o video (Maiusc: verso opposto)";
    D_FULL: "Full screen (Esc to exit)", "Schermo intero (Esc per uscire)";
    D_CLOSE: "Close; while renaming, confirm", "Chiudi; mentre rinomini, conferma";
    D_INFO: "Information about the file", "Informazioni sul file";
    D_ALL: "Select all formats", "Seleziona tutti i formati";
    D_MEDIA: "Photos and videos only, or everything again", "Solo foto e video, oppure di nuovo tutto";
    D_OPEN: "Open a file", "Apri un file";
    D_COPY: "Copy the file", "Copia il file";
    D_REVEAL: "Show in folder", "Mostra nella cartella";
    D_RENAME: "Rename the file or move it to another folder", "Rinomina il file o lo sposta in un'altra cartella";
    D_DELETE: "Move the file to the Recycle Bin", "Sposta il file nel cestino";
    D_UNDO: "Restore the deleted file, or undo a move or rotation", "Ripristina il file eliminato, o annulla spostamento e rotazione";
    D_KEYS: "These shortcuts", "Queste scorciatoie";
}

// ---------------------------------------------------------------- numeri, unità, date

/// Mette il segno dei decimali della lingua in un numero scritto col punto.
pub fn decimal(s: &str) -> String {
    if now() == Lang::It { s.replace('.', ",") } else { s.into() }
}

/// Un numero con al massimo `n` decimali, senza zeri inutili in fondo.
pub fn num(v: f64, n: usize) -> String {
    let s = format!("{v:.n$}");
    decimal(if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s })
}

pub fn thousands() -> char {
    if now() == Lang::It { '.' } else { ',' }
}

pub fn bytes_unit(b: u64) -> &'static str {
    if now() == Lang::It || b == 1 { "byte" } else { "bytes" }
}

/// L'inglese scrive il mese a lettere: 03/04 si leggerebbe in due modi.
pub fn date(day: u16, month: u16, year: u16) -> String {
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match now() {
        Lang::It => format!("{day:02}/{month:02}/{year}"),
        Lang::En => format!("{day} {} {year}", M[(month.clamp(1, 12) - 1) as usize]),
    }
}

/// La lingua è una sola per tutto il programma: le prove che la cambiano vanno una alla volta.
#[cfg(test)]
pub fn testing(l: Lang) -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    set(l);
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(s: &str) -> Vec<&str> {
        let mut v: Vec<&str> = s.match_indices('{').map(|(i, _)| &s[i..i + 3]).collect();
        v.sort();
        v
    }

    #[test]
    fn every_text_is_translated() {
        // Parole che si scrivono allo stesso modo nelle due lingue.
        const SAME: [&str; 7] = ["VOLUME", "I_ISO", "I_FLASH", "I_COPYRIGHT", "I_ALBUM", "D_ZOOM", "K_FULL"];
        assert!(ALL.len() > 150);
        for (id, t) in ALL {
            assert!(!t.en.trim().is_empty(), "{id}: manca l'inglese");
            assert!(!t.it.trim().is_empty(), "{id}: manca l'italiano");
            assert!(t.en != t.it || SAME.contains(id), "{id}: non è tradotto ({:?})", t.en);
            assert_eq!(marks(t.en), marks(t.it), "{id}: i segnaposto non coincidono");
            assert!(!t.en.contains(['à', 'è', 'é', 'ì', 'ò', 'ù']), "{id}: l'inglese sembra italiano ({:?})", t.en);
            assert_eq!(t.en.lines().count(), t.it.lines().count(), "{id}: righe diverse");
        }
    }

    /// I testi fra virgolette di un file, senza commenti né prove.
    fn literals(src: &str) -> Vec<String> {
        // Su Windows git può scrivere i file con la fine riga di Windows.
        let src = src.replace('\r', "");
        let src = src.split("#[cfg(test)]\nmod tests").next().unwrap();
        let c: Vec<char> = src.chars().collect();
        let (mut out, mut i) = (vec![], 0);
        while i < c.len() {
            match c[i] {
                '/' if c.get(i + 1) == Some(&'/') => {
                    while i < c.len() && c[i] != '\n' {
                        i += 1;
                    }
                }
                '\'' if c.get(i + 1) == Some(&'\\') => {
                    i += 3;
                    while i < c.len() && c[i] != '\'' {
                        i += 1;
                    }
                }
                '\'' if c.get(i + 2) == Some(&'\'') => i += 2,
                '"' => {
                    let mut s = String::new();
                    i += 1;
                    while i < c.len() && c[i] != '"' {
                        if c[i] == '\\' {
                            i += 1;
                            s.push(' ');
                        } else {
                            s.push(c[i]);
                        }
                        i += 1;
                    }
                    out.push(s);
                }
                _ => {}
            }
            i += 1;
        }
        out
    }

    /// Una frase: almeno due parole vere di fila, oppure una lettera accentata.
    fn sentence(s: &str) -> bool {
        let clean: String = s.split('{').enumerate().map(|(i, p)| if i == 0 { p } else { p.split_once('}').map_or("", |x| x.1) }).collect();
        let word = |w: &str| w.chars().count() > 1 && w.trim_end_matches(['.', ',', ':', '!', '?', '…']).chars().all(|c| c.is_alphabetic() || c == '\'');
        let w: Vec<bool> = clean.split_whitespace().map(word).collect();
        w.windows(2).any(|p| p[0] && p[1]) || clean.chars().any(|c| "àèéìòù".contains(c))
    }

    #[test]
    fn no_text_outside_this_file() {
        assert_eq!(literals("a(\"uno due\"); // \"no\"\nb('\"', \"x\\\"y\")"), ["uno due", "x y"]);
        assert!(sentence("Apri un file") && sentence("Velocità") && sentence("{name} non parte") && !sentence("{w} × {h}") && !sentence("palantir.exe"));
        // openwith.rs contiene i nomi dei programmi da riconoscere; gfx.rs, office e decode quelli dei caratteri.
        const FINE: [&str; 12] = [
            "Segoe UI", "Segoe Fluent Icons", "Segoe MDL", "Cascadia Mono", "JetBrains Mono", "Courier New", "Times New Roman", "Media Foundation", "PowerPoint Document", "jpg jpeg",
            "Calibri Light", "Microsoft Windows CurrentVersion",
        ];
        let files: [(&str, &str); 24] = [
            ("app.rs", include_str!("app.rs")),
            ("decode.rs", include_str!("decode.rs")),
            ("draw.rs", include_str!("draw.rs")),
            ("fileops.rs", include_str!("fileops.rs")),
            ("folder.rs", include_str!("folder.rs")),
            ("formats.rs", include_str!("formats.rs")),
            ("gfx.rs", include_str!("gfx.rs")),
            ("info.rs", include_str!("info.rs")),
            ("loader.rs", include_str!("loader.rs")),
            ("main.rs", include_str!("main.rs")),
            ("media.rs", include_str!("media.rs")),
            ("openwith.rs", include_str!("openwith.rs").split("const NOISE").nth(1).unwrap().split_once("];").unwrap().1),
            ("pdf.rs", include_str!("pdf.rs")),
            ("preview.rs", include_str!("preview.rs")),
            ("rotate.rs", include_str!("rotate.rs")),
            ("text.rs", include_str!("text.rs")),
            ("ui.rs", include_str!("ui.rs")),
            ("update.rs", include_str!("update.rs")),
            ("util.rs", include_str!("util.rs")),
            ("window.rs", include_str!("window.rs")),
            ("office/docx.rs", include_str!("office/docx.rs")),
            ("office/grid.rs", include_str!("office/grid.rs")),
            ("office/legacy.rs", include_str!("office/legacy.rs")),
            ("office/pptx.rs", include_str!("office/pptx.rs")),
        ];
        let mut bad = vec![];
        for (name, src) in files {
            // Il codice delle sole prove automatiche non si vede mai.
            let src = src.split("pub fn describe").next().unwrap();
            for l in literals(src) {
                if sentence(&l) && !FINE.iter().any(|f| l.contains(f)) {
                    bad.push(format!("{name}: {l:?}"));
                }
            }
        }
        assert!(bad.is_empty(), "testi da spostare in lang.rs:\n{}", bad.join("\n"));
    }

    #[test]
    fn numbers_and_dates() {
        let _g = testing(Lang::It);
        assert_eq!((num(1.5, 2), num(2.0, 1), num(10.0, 0), date(3, 4, 2026)), ("1,5".into(), "2".into(), "10".into(), "03/04/2026".into()));
        assert_eq!(OF.with(&["1", "9"]), "1 di 9");
        set(Lang::En);
        assert_eq!((num(1.5, 2), date(3, 4, 2026)), ("1.5".into(), "3 Apr 2026".into()));
        assert_eq!(OF.with(&["1", "9"]), "1 of 9");
        assert_eq!(&*CLOSE, "Close");
    }
}

# Da fare

Situazione al 29 dicembre 2026, dopo la pubblicazione della versione 1.4.0.
Tutto ciò che era stato chiesto è fatto e pubblicato. Restano solo controlli e pulizie, in ordine di importanza.

## Da provare su un computer vero

1. **Rotazione di un video del telefono.** Le prove automatiche usano video MP4 e MOV creati apposta, non girati con un telefono. Su una copia: ruotarlo, passare a un altro file, tornare indietro, poi Ctrl+Z.
2. **"Apri con" → Foto.** Corretto: Foto deve mostrare l'immagine, non le raccolte. La prova automatica usa un'app dello Store finta, perché sulle macchine di GitHub Foto non c'è.
3. **Rotazione in attesa allo spegnimento.** Ruotare un video e spegnere Windows senza chiudere Palantir: riaprendolo deve essere girato. Provata finora solo la chiusura del programma.
4. **Effetto elastico dello scorrimento.** Che sia piacevole lo può giudicare solo chi lo usa.

5. **Colonna "Tipo" di Esplora file.** Dopo l'aggiornamento deve dire "File JPG", "File ARW" e così via. La prova automatica usa un Windows in inglese ("JPG File").
6. **Foto CR3** (Canon recenti). Provate solo con un campione costruito: non se n'è trovato uno vero da scaricare.

## Varianti che ancora non si aprono

- `.raw` di Kodak C330 e Pentax Optio S4: dati grezzi senza alcuna descrizione.
- `.heif` con dentro JPEG o dati non compressi. Quelli di iPhone e fotocamere si aprono.
- Una variante di `.jxr` (RGBA a 8 bit), che il codec di Windows rifiuta.

## Pulizie

7. **Rami vecchi** `main` e `claude/optimistic-gates-htj3n0`: non servono più, ma da qui l'eliminazione è stata rifiutata per mancanza di permessi. Lasciarli non fa danni.

## Da sapere prima di mettere mano al programma

- Il ramo principale è `claude/confident-davinci-qceuw2`, non `main`.
- **Non eliminare la release v1.1.0**: la compilazione prende da lì `libmpv-2.dll` (`tools/fetch-mpv.ps1`).
- La rotazione di un video si salva quando lo si lascia o si chiude il programma, non subito: Windows blocca il file durante la riproduzione.
- Si salvano solo MP4, M4V e MOV. Gli altri video girano solo a schermo, per scelta: niente ricodifica.
- L'installer non deve dare un nome ai tipi di file (`Palantir.Image` e simili): senza nome, Windows scrive il formato nella colonna "Tipo".
- I RAW mostrano l'anteprima fatta dalla fotocamera. Solo se manca, o è sotto i 1000 pixel, si sviluppano i dati del sensore (`extra.rs`): può servire qualche secondo.

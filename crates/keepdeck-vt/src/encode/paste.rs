//! A paste, as xterm 5.5 sends it (`browser/Clipboard.ts:13-26`).

#[cfg(test)]
mod tests;

/// The bytes a paste of `text` sends: each line break (`\r\n` or `\n`)
/// becomes `\r` (`prepareTextForTerminal`), and the whole is wrapped in
/// `ESC [ 200 ~` … `ESC [ 201 ~` when the program asked for bracketed paste
/// (`bracketTextForPaste`). Nothing else is filtered.
pub fn encode_paste(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        [b"\x1b[200~", text.as_bytes(), b"\x1b[201~"].concat()
    } else {
        text.into_bytes()
    }
}

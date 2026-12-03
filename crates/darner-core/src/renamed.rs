//! What a PC keeps from before the project was renamed: until v2026.12.01 the program was
//! `victory.exe`, its settings began `VICTORY_` and its folder was `%LOCALAPPDATA%\victory`.
//! SebastianVI moves, links and copies nothing of those: only [`new_names`] is kept, for a
//! launcher line or `--set` that still says `VICTORY_X`.

const OLD_PREFIX: &str = "VICTORY_";
const NEW_PREFIX: &str = "DARNER_";

/// `text` (a settings file) with every line that sets an old name setting the new one.
pub fn new_names(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    for line in text.split_inclusive('\n') {
        let indent = line.len() - line.trim_start().len();
        match line[indent..].strip_prefix(OLD_PREFIX) {
            Some(rest) => {
                out.push_str(&line[..indent]);
                out.push_str(NEW_PREFIX);
                out.push_str(rest);
            }
            None => out.push_str(line),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_setting_names_become_the_new_ones() {
        let text = "VICTORY_MENU_RES=1440\r\n  VICTORY_TEX_PARK=1\n# VICTORY_NOTE\nOTHER=VICTORY_X\nDARNER_A=2";
        assert_eq!(
            new_names(text),
            "DARNER_MENU_RES=1440\r\n  DARNER_TEX_PARK=1\n# VICTORY_NOTE\nOTHER=VICTORY_X\nDARNER_A=2"
        );
    }
}

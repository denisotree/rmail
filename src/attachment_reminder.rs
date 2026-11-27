//! The words that say a message carries a file (#236), to ask before it goes
//! out with none, as Thunderbird, Evolution and Roundcube do. Only what the
//! user wrote counts: quoted lines, the signature and links are left out.

use crate::ui_message::UiMessage;

/// Words that suggest a message has a file attached, as a comma-separated
/// list that each language translates. English always counts too, as people
/// write in English whatever their app's language. A word matches when no
/// letter follows it (and, for a phrase, none comes before it), so a list names
/// each form, and an entry starting with a dot matches file names with that
/// extension.
pub(crate) fn keywords() -> UiMessage {
    UiMessage::plain(
        "attach, attached, attaching, attachment, attachments, enclosed, enclosure, CV, résumé, cover letter, .pdf, .doc, .docx, .xls, .xlsx, .ppt, .pptx, .odt, .ods, .odp, .rtf, .zip",
    )
}

/// The first keyword of `lists` that `text` mentions, as the list writes it.
pub(crate) fn mentioned(text: &str, lists: &[&str]) -> Option<String> {
    let text = text
        .split_whitespace()
        .filter(|word| !is_link(word))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    lists
        .iter()
        .flat_map(|list| list.split(','))
        .map(str::trim)
        .filter(|keyword| !keyword.is_empty())
        .find(|keyword| {
            let keyword = keyword
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            found(&text, &keyword)
        })
        .map(str::to_owned)
}

/// What the user wrote of a message: `subject` when it counts, and `body`
/// without quoted lines, without the `signature` the composer put in, and
/// without anything past a signature separator.
pub(crate) fn own_text(subject: Option<&str>, body: &str, signature: Option<&str>) -> String {
    let body = match signature
        .map(str::trim)
        .filter(|signature| !signature.is_empty())
    {
        Some(signature) => body.replacen(signature, "", 1),
        None => body.to_owned(),
    };
    let mut text = subject.unwrap_or_default().to_owned();
    for line in body.lines() {
        if matches!(line.trim_end(), "--" | "-- ") {
            break;
        }
        if line.trim_start().starts_with('>') {
            continue;
        }
        text.push('\n');
        text.push_str(line);
    }
    text
}

fn found(text: &str, keyword: &str) -> bool {
    if keyword.starts_with('.') {
        // A file name with that extension, such as "report.pdf".
        return text.split(' ').any(|word| {
            let word = word.trim_end_matches(|c: char| !c.is_alphanumeric());
            word.len() > keyword.len() && word.ends_with(keyword)
        });
    }
    // Letters may come before a single word, as in a compound word such as
    // German "Dateianhang", but not after it, and not before a phrase: "te
    // envío" is not in "este envío". Chinese and Japanese words have no
    // spaces to tell where they end.
    let unbounded = keyword.chars().any(is_cjk);
    let phrase = keyword.contains(' ');
    text.match_indices(keyword).any(|(start, matched)| {
        unbounded
            || (!(phrase
                && text[..start]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphabetic))
                && !text[start + matched.len()..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphabetic))
    })
}

fn is_link(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    ["http://", "https://", "ftp://", "www.", "mailto:"]
        .iter()
        .any(|start| word.starts_with(start))
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_need_the_whole_word_or_a_file_name() {
        let english = [keywords().key()];
        let mentioned = |text| mentioned(text, &english);
        assert_eq!(
            mentioned("I've Attached the plan."),
            Some("attached".into())
        );
        assert_eq!(mentioned("See attachments!"), Some("attachments".into()));
        assert_eq!(
            mentioned("Here's my\n cover\n letter"),
            Some("cover letter".into())
        );
        assert_eq!(mentioned("Read report.PDF tonight"), Some(".pdf".into()));
        // No letter may follow the word.
        assert_eq!(mentioned("an attachmentless note"), None);
        // Nor does a link mention one.
        assert_eq!(mentioned("https://example.com/attachment/1.pdf"), None);
        assert_eq!(
            mentioned("We resume on Monday, as attaching is optional"),
            Some("attaching".into())
        );
        assert_eq!(mentioned("We resume on Monday."), None);
        assert_eq!(mentioned("Just .pdf"), None);
    }

    #[test]
    fn a_phrase_starts_at_a_word() {
        // Letters may come before a single word, but not before a phrase.
        let lists = ["te envío, cover letter"];
        assert_eq!(
            mentioned("Te envío el plan", &lists),
            Some("te envío".into())
        );
        assert_eq!(mentioned("Revisa este envío", &lists), None);
        assert_eq!(mentioned("Do discover letter things", &lists), None);
        assert_eq!(
            mentioned("My cover letter is ready", &lists),
            Some("cover letter".into())
        );
    }

    #[test]
    fn each_language_adds_its_own_words() {
        let lists = [keywords().key(), "Anhang, anbei, 添付"];
        assert_eq!(
            mentioned("Siehe Dateianhang.", &lists),
            Some("Anhang".into())
        );
        assert_eq!(
            mentioned("ファイルを添付しました", &lists),
            Some("添付".into())
        );
        assert_eq!(mentioned("Anhänge", &["Anhang"]), None);
    }

    /// What `lang/<language>` translates the keyword list to.
    fn catalog_list(language: &str) -> String {
        let path = format!(
            "{}/lang/{language}/LC_MESSAGES/rmail.po",
            env!("CARGO_MANIFEST_DIR")
        );
        let po = std::fs::read_to_string(path).unwrap();
        let unquote = |line: &str| {
            let line = line.trim();
            let line = line
                .trim_start_matches("msgid")
                .trim_start_matches("msgstr");
            line.trim().trim_matches('"').to_owned()
        };
        let (mut id, mut text, mut field) = (String::new(), String::new(), "");
        for line in po.lines() {
            if line.starts_with("msgid ") {
                (id, field) = (unquote(line), "id");
            } else if line.starts_with("msgstr ") {
                (text, field) = (unquote(line), "str");
            } else if line.starts_with('"') {
                let piece = line.trim().trim_matches('"');
                match field {
                    "id" => id.push_str(piece),
                    "str" => text.push_str(piece),
                    _ => {}
                }
            } else {
                if id == keywords().key() && field == "str" {
                    return text;
                }
                field = "";
            }
        }
        panic!("no keyword list in the {language} catalog");
    }

    #[test]
    fn russian_forms_are_matched() {
        let russian = catalog_list("ru");
        let lists = [keywords().key(), russian.as_str()];
        for text in [
            "Прикрепляю договор.",
            "Договор во вложении",
            "Я прикреплю файл завтра",
            "Завтра приложу скан",
            "Вложу в письмо",
            "Прикреплённый файл ниже",
            "Прикрепленные документы ниже",
            "Вложенная таблица",
            "Приложенный отчёт",
            "Смотрите моё резюме.",
            "Вот сопроводительное письмо",
            "Вложение: договор",
        ] {
            assert!(mentioned(text, &lists).is_some(), "{text}");
        }
        for text in [
            "Скачайте приложение",
            "Это мобильное приложение работает",
            "Подведём резюме встречи",
        ] {
            assert!(mentioned(text, &lists).is_none(), "{text}");
        }
    }

    #[test]
    fn only_what_the_user_wrote_counts() {
        let body = "Here it is.\n> I attached the old one\n\nBest,\nAlex\n-- \nAttached: nothing";
        let text = own_text(None, body, Some("Best,\nAlex"));
        assert!(
            !text.contains("attached") && !text.contains("Attached"),
            "{text}"
        );
        assert!(text.contains("Here it is."));
        let text = own_text(Some("Report attached"), "Hi", None);
        assert_eq!(mentioned(&text, &["attached"]), Some("attached".into()));
    }
}

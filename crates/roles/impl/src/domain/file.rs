//! A role file's format: `<id>.json` in the role folder, its id in its
//! NAME — so a record cannot disagree with its own address — and its fields
//! in a JSON object a person can edit by hand.
//!
//! Reading here is parsing only: what the fields MEAN for the id they stand
//! under — a built-in's edit, a role of the user's own, a refusal — is the
//! merge's question ([`super::catalog`]). A wrong-typed text reads as an
//! empty one, refused there by the shared text check: "missing" and "not
//! text" call for the same fix.

use serde::Serialize;
use serde_json::{Map, Value};
use ts_rs::TS;

use super::role::{DeclaredStanding, Grants, Place, RoleTexts, Shape, Standing};

/// One file of the role folder: the id its name carries, and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleFile {
    pub id: String,
    pub bytes: Vec<u8>,
}

/// Why the folder gave no files, or took no write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum FolderFault {
    /// It said why — the system's own words, carried as data.
    Failed { detail: String },
    /// It gave no answer: none within its limit, or the work broke.
    NoAnswer,
}

/// One file as the catalog holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// An object with its fields read.
    Record(Record),
    /// Bytes that are no record at all.
    Unparsed(Unparsed),
}

/// Why a file's bytes are no record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub enum Unparsed {
    /// Not UTF-8 — a hand edit in another encoding.
    NotText,
    NotJson,
    /// JSON, but not an object.
    NotObject,
}

/// A record's fields as the file gives them, texts tidied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub texts: RoleTexts,
    /// The file says `coreLines`, and not as a count its charter has: the
    /// texts read with no core.
    pub core_ignored: bool,
    /// The built-in pseudonym the role implements — none in a file that
    /// declares its own, as every file written before pseudonyms does.
    pub implements: Field<String>,
    pub repeatable: Field<bool>,
    /// "leads" among them: a file written before pseudonyms says a head of
    /// one's own so.
    pub standing: Field<Standing>,
    /// A list of powers by name — none in a file written before there were
    /// any.
    pub grants: Field<Grants>,
}

/// One optional field of a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field<T> {
    Absent,
    Valid(T),
    /// Present, and not a value the field takes — `"standing": "boss"`
    /// among them.
    Invalid,
}

/// What `bytes` hold.
pub fn read_entry(bytes: &[u8]) -> Entry {
    let Ok(text) = String::from_utf8(bytes.to_vec()) else {
        return Entry::Unparsed(Unparsed::NotText);
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Entry::Unparsed(Unparsed::NotJson);
    };
    let Value::Object(fields) = value else {
        return Entry::Unparsed(Unparsed::NotObject);
    };
    let repeatable = match fields.get("repeatable") {
        None => Field::Absent,
        Some(Value::Bool(repeatable)) => Field::Valid(*repeatable),
        Some(_) => Field::Invalid,
    };
    let standing = match fields.get("standing").map(Value::as_str) {
        None => Field::Absent,
        Some(Some("leads")) => Field::Valid(Standing::Leads),
        Some(Some("reports")) => Field::Valid(Standing::Reports),
        Some(Some("peer")) => Field::Valid(Standing::Peer),
        Some(_) => Field::Invalid,
    };
    let implements = match fields.get("implements") {
        None => Field::Absent,
        Some(Value::String(pseudonym)) => Field::Valid(pseudonym.clone()),
        Some(_) => Field::Invalid,
    };
    // Read by the names a write puts down, so the two cannot spell a power
    // apart. A name this build does not know makes the list invalid, never
    // shorter: a file read with a power dropped would lose it at its next
    // write.
    let grants = match fields.get("grants") {
        None => Field::Absent,
        Some(value) => serde_json::from_value::<Grants>(value.clone()).map_or(Field::Invalid, Field::Valid),
    };
    let mut texts = texts_of(&fields);
    // None in a file written before a charter had a core: all details.
    let core_lines = match fields.get("coreLines") {
        None => Some(0),
        Some(value) => value.as_u64().and_then(|count| usize::try_from(count).ok()).filter(|count| *count <= texts.charter.len()),
    };
    texts.core_lines = core_lines.unwrap_or(0);
    Entry::Record(Record { texts, core_ignored: core_lines.is_none(), implements, repeatable, standing, grants })
}

/// The texts with no core marked.
fn texts_of(fields: &Map<String, Value>) -> RoleTexts {
    let text = |value: Option<&Value>| value.and_then(Value::as_str).unwrap_or_default().to_string();
    let charter = match fields.get("charter") {
        Some(Value::Array(lines)) => lines.iter().map(|line| text(Some(line))).collect(),
        _ => Vec::new(),
    };
    RoleTexts { label: text(fields.get("label")), summary: text(fields.get("summary")), charter, core_lines: 0 }.tidied()
}

/// The file a write puts down: `texts`, and `shape` for a role of the user's
/// own — a built-in's file holds texts alone, since what the role IS stays
/// the deck's. Indented, for the person who opens it.
pub fn content_of(texts: &RoleTexts, shape: Option<&Shape>) -> String {
    #[derive(Serialize)]
    struct Form<'a> {
        label: &'a str,
        summary: &'a str,
        charter: &'a [String],
        /// Said only by a charter that has a core. A build that does not
        /// know it still reads the whole charter.
        #[serde(rename = "coreLines", skip_serializing_if = "Option::is_none")]
        core_lines: Option<usize>,
        /// A role that implements a built-in's pseudonym names it, and
        /// says nothing of where it stands or whether it is numbered —
        /// that is the pseudonym's.
        #[serde(skip_serializing_if = "Option::is_none")]
        implements: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        repeatable: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        standing: Option<&'static str>,
        /// A role of the user's own says it even when it grants nothing, so
        /// the person who opens the file sees that rather than wonder.
        #[serde(skip_serializing_if = "Option::is_none")]
        grants: Option<&'a Grants>,
    }
    let place = shape.map(|shape| &shape.place);
    let declared = |place: &Place| match place {
        Place::Declares { standing, repeatable } => Some((*standing, *repeatable)),
        Place::Implements { .. } => None,
    };
    let form = Form {
        label: &texts.label,
        summary: &texts.summary,
        charter: &texts.charter,
        core_lines: (texts.core_lines > 0).then_some(texts.core_lines),
        implements: place.and_then(|place| match place {
            Place::Implements { pseudonym } => Some(pseudonym.as_str()),
            Place::Declares { .. } => None,
        }),
        repeatable: place.and_then(declared).map(|(_, repeatable)| repeatable),
        standing: place.and_then(declared).map(|(standing, _)| match standing {
            DeclaredStanding::Reports => "reports",
            DeclaredStanding::Peer => "peer",
        }),
        grants: shape.map(|shape| &shape.grants),
    };
    serde_json::to_string_pretty(&form).expect("texts and flags always serialize")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::role::Capability;

    fn texts(label: &str, summary: &str, charter: &[&str]) -> RoleTexts {
        RoleTexts { label: label.into(), summary: summary.into(), charter: charter.iter().map(|line| line.to_string()).collect(), core_lines: 0 }
    }

    fn record(json: &str) -> Record {
        match read_entry(json.as_bytes()) {
            Entry::Record(record) => record,
            other => panic!("{json} read as {other:?}"),
        }
    }

    #[test]
    fn bytes_that_are_no_record_say_why() {
        assert_eq!(read_entry(&[0xff, 0xfe, b'{']), Entry::Unparsed(Unparsed::NotText));
        assert_eq!(read_entry(b"{ label: Docs"), Entry::Unparsed(Unparsed::NotJson));
        assert_eq!(read_entry(b"[\"Docs\"]"), Entry::Unparsed(Unparsed::NotObject));
    }

    #[test]
    fn a_record_s_texts_read_tidied_and_a_wrong_typed_one_reads_empty() {
        let read = record(r#"{"label":" Docs ","summary":7,"charter":[" You WRITE. ",null]}"#);
        assert_eq!(read.texts, texts("Docs", "", &["You WRITE.", ""]));
        assert_eq!(record(r#"{"charter":"one line"}"#).texts.charter, Vec::<String>::new());
    }

    #[test]
    fn a_core_is_a_count_its_charter_has_and_any_other_mark_reads_as_none() {
        let core = |mark: &str| {
            let read = record(&format!(r#"{{"charter":["a","b"]{mark}}}"#));
            assert_eq!(read.texts.charter, ["a", "b"], "{mark}");
            (read.texts.core_lines, read.core_ignored)
        };
        assert_eq!(core(""), (0, false), "a file written before a charter had a core");
        assert_eq!(core(r#","coreLines":0"#), (0, false));
        assert_eq!(core(r#","coreLines":2"#), (2, false), "a charter that is all core");
        for wrong in ["3", "-1", "1.5", "null", r#""1""#, "[1]"] {
            assert_eq!(core(&format!(r#","coreLines":{wrong}"#)), (0, true), "{wrong}");
        }
    }

    #[test]
    fn the_shape_fields_read_absent_valid_or_invalid() {
        let bare = record(r#"{}"#);
        assert_eq!((bare.implements.clone(), bare.repeatable, bare.standing), (Field::Absent, Field::Absent, Field::Absent));
        let set = record(r#"{"repeatable":false,"standing":"peer"}"#);
        assert_eq!((set.repeatable, set.standing), (Field::Valid(false), Field::Valid(Standing::Peer)));
        assert_eq!(record(r#"{"standing":"reports"}"#).standing, Field::Valid(Standing::Reports));
        assert_eq!(record(r#"{"standing":"leads"}"#).standing, Field::Valid(Standing::Leads), "a head of one's own, written before pseudonyms");
        let wrong = record(r#"{"repeatable":null,"standing":"boss"}"#);
        assert_eq!((wrong.repeatable, wrong.standing), (Field::Invalid, Field::Invalid));
        assert_eq!(record(r#"{"repeatable":"yes","standing":1}"#).standing, Field::Invalid);
        // A pseudonym is a name; what it names is the merge's to judge.
        assert_eq!(record(r#"{"implements":"reviewer"}"#).implements, Field::Valid("reviewer".to_string()));
        assert_eq!(record(r#"{"implements":"gone"}"#).implements, Field::Valid("gone".to_string()));
        for wrong in ["null", "1", r#"["reviewer"]"#] {
            assert_eq!(record(&format!(r#"{{"implements":{wrong}}}"#)).implements, Field::Invalid, "{wrong}");
        }
    }

    #[test]
    fn the_grants_read_absent_valid_or_invalid() {
        assert_eq!(record(r#"{}"#).grants, Field::Absent, "a file written before there were grants");
        let some: Grants = [Capability::ManageBoard, Capability::CreateRoles].into_iter().collect();
        assert_eq!(record(r#"{"grants":["manageBoard","createRoles","manageBoard"]}"#).grants, Field::Valid(some));
        assert_eq!(record(r#"{"grants":[]}"#).grants, Field::Valid(Grants::NONE));
        // The name the power had while it only started agents.
        let manages: Grants = [Capability::ManageAgents, Capability::ManageBoard].into_iter().collect();
        assert_eq!(record(r#"{"grants":["spawnAgents","manageBoard"]}"#).grants, Field::Valid(manages.clone()));
        assert_eq!(serde_json::to_string(&manages).unwrap(), r#"["manageAgents","manageBoard"]"#, "a write says the new name");
        for wrong in [r#""manageBoard""#, "null", r#"["manageBoard","rule"]"#, r#"["ManageBoard"]"#, "[1]"] {
            assert_eq!(record(&format!(r#"{{"grants":{wrong}}}"#)).grants, Field::Invalid, "{wrong}");
        }
    }

    #[test]
    fn what_a_write_puts_down_reads_back_as_written() {
        let written = RoleTexts { core_lines: 1, ..texts("Docs", "writes the docs", &["You WRITE.", "You do not ship."]) };
        let grants: Grants = [Capability::AssignWork, Capability::ManageAgents].into_iter().collect();
        let declares = Shape { place: Place::Declares { standing: DeclaredStanding::Peer, repeatable: false }, grants: grants.clone() };
        let own = record(&content_of(&written, Some(&declares)));
        let fields = Record { texts: written.clone(), core_ignored: false, implements: Field::Absent, repeatable: Field::Valid(false), standing: Field::Valid(Standing::Peer), grants: Field::Valid(grants.clone()) };
        assert_eq!(own, fields);
        // One that implements names the pseudonym, and nothing of its place.
        let implements = Shape { place: Place::Implements { pseudonym: "reviewer".into() }, grants: grants.clone() };
        let deep = record(&content_of(&written, Some(&implements)));
        assert_eq!(deep, Record { texts: written.clone(), core_ignored: false, implements: Field::Valid("reviewer".into()), repeatable: Field::Absent, standing: Field::Absent, grants: Field::Valid(grants) });
        let edit = record(&content_of(&written, None));
        assert_eq!(edit, Record { texts: written, core_ignored: false, implements: Field::Absent, repeatable: Field::Absent, standing: Field::Absent, grants: Field::Absent });
    }

    #[test]
    fn a_written_file_is_indented_for_the_person_who_opens_it() {
        let content = content_of(&texts("Docs", "writes", &["You WRITE."]), None);
        assert_eq!(content, "{\n  \"label\": \"Docs\",\n  \"summary\": \"writes\",\n  \"charter\": [\n    \"You WRITE.\"\n  ]\n}");
    }

    #[test]
    fn a_role_of_one_s_own_that_grants_nothing_says_so_in_its_file() {
        let content = content_of(&texts("Docs", "writes", &["You WRITE."]), Some(&Shape::DEFAULT));
        assert!(content.ends_with("\"standing\": \"reports\",\n  \"grants\": []\n}"), "{content}");
    }
}

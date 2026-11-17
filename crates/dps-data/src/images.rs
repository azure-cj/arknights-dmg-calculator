//! Operator avatars from the community wiki at <https://arknights.wiki.gg>.
//!
//! The wiki names avatar files after the operator's English name:
//! `File:Exusiai icon.png` (base art) and `File:Exusiai Elite 2 icon.png`
//! (Elite 2 art, 4-star and up). [`ImageKind::wiki_title`] builds those names,
//! [`imageinfo_url`] asks the wiki where up to [`TITLES_PER_QUERY`] of them
//! live, and [`parse_imageinfo`] reads the answer.
//!
//! The art belongs to Hypergryph and Yostar. The apps download it onto the
//! player's own device ([`ImageIndex`] records what was found); it isn't
//! shipped with the code.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

/// The wiki's MediaWiki API.
pub const WIKI_API: &str = "https://arknights.wiki.gg/api.php";

/// Most titles one API query may ask about.
pub const TITLES_PER_QUERY: usize = 50;

/// Which avatar to fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageKind {
    /// Base art, used at Elite 0 and 1.
    Icon,
    /// Elite 2 art.
    Elite2Icon,
}

impl ImageKind {
    pub const ALL: [ImageKind; 2] = [ImageKind::Icon, ImageKind::Elite2Icon];

    /// The wiki file title for an operator's English name.
    pub fn wiki_title(self, name: &str) -> String {
        match self {
            ImageKind::Icon => format!("File:{name} icon.png"),
            ImageKind::Elite2Icon => format!("File:{name} Elite 2 icon.png"),
        }
    }

    /// File name to save the image under, keyed by operator id.
    pub fn file_name(self, id: &str) -> String {
        match self {
            ImageKind::Icon => format!("{id}.png"),
            ImageKind::Elite2Icon => format!("{id}_e2.png"),
        }
    }
}

/// Avatars found for one operator, as file names in the images folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperatorImages {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elite2_icon: Option<String>,
}

impl OperatorImages {
    /// The avatar to show at `elite`: Elite 2 art when there is some, else the base art.
    pub fn for_elite(&self, elite: u8) -> Option<&str> {
        let e2 = if elite >= 2 { self.elite2_icon.as_deref() } else { None };
        e2.or(self.icon.as_deref())
    }

    pub fn get(&self, kind: ImageKind) -> Option<&str> {
        match kind {
            ImageKind::Icon => self.icon.as_deref(),
            ImageKind::Elite2Icon => self.elite2_icon.as_deref(),
        }
    }

    pub fn set(&mut self, kind: ImageKind, file: Option<String>) {
        match kind {
            ImageKind::Icon => self.icon = file,
            ImageKind::Elite2Icon => self.elite2_icon = file,
        }
    }
}

/// `index.json` in the images folder: which avatar files exist, by operator id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageIndex {
    pub source: String,
    pub operators: BTreeMap<String, OperatorImages>,
}

/// The API URL that asks where each of `titles` is stored.
pub fn imageinfo_url(titles: &[String]) -> String {
    format!(
        "{WIKI_API}?action=query&format=json&formatversion=2&prop=imageinfo&iiprop=url&titles={}",
        percent_encode(&titles.join("|"))
    )
}

/// Reads an imageinfo answer: each asked-for title maps to its download URL,
/// or `None` when the wiki has no such file.
///
/// The wiki may rewrite a title (`File:X_icon.png` becomes `File:X icon.png`);
/// results are keyed by the title as it was asked.
pub fn parse_imageinfo(json: &str) -> Result<HashMap<String, Option<String>>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Answer {
        query: Query,
    }
    #[derive(Deserialize)]
    struct Query {
        #[serde(default)]
        normalized: Vec<Rename>,
        #[serde(default)]
        pages: Vec<Page>,
    }
    #[derive(Deserialize)]
    struct Rename {
        from: String,
        to: String,
    }
    #[derive(Deserialize)]
    struct Page {
        title: String,
        #[serde(default)]
        imageinfo: Vec<Info>,
    }
    #[derive(Deserialize)]
    struct Info {
        url: String,
    }

    let answer: Answer = serde_json::from_str(json)?;
    let mut found: HashMap<String, Option<String>> = answer
        .query
        .pages
        .into_iter()
        .map(|p| (p.title, p.imageinfo.into_iter().next().map(|i| i.url)))
        .collect();
    for rename in answer.query.normalized {
        if let Some(url) = found.get(&rename.to).cloned() {
            found.insert(rename.from, url);
        }
    }
    Ok(found)
}

/// Percent-encodes everything except unreserved URL characters, as UTF-8.
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_file_names() {
        assert_eq!(ImageKind::Icon.wiki_title("Ch'en"), "File:Ch'en icon.png");
        assert_eq!(ImageKind::Elite2Icon.wiki_title("Exusiai"), "File:Exusiai Elite 2 icon.png");
        assert_eq!(ImageKind::Icon.file_name("char_103_angel"), "char_103_angel.png");
        assert_eq!(ImageKind::Elite2Icon.file_name("char_103_angel"), "char_103_angel_e2.png");
    }

    #[test]
    fn encodes_names_with_accents_and_quotes() {
        let url = imageinfo_url(&["File:Pozëmka icon.png".into(), "File:Ch'en icon.png".into()]);
        assert!(url.ends_with("titles=File%3APoz%C3%ABmka%20icon.png%7CFile%3ACh%27en%20icon.png"), "{url}");
    }

    #[test]
    fn reads_found_missing_and_renamed_titles() {
        let json = r#"{"batchcomplete":true,"query":{
            "normalized":[{"fromencoded":false,"from":"File:Kroos_icon.png","to":"File:Kroos icon.png"}],
            "pages":[
                {"ns":6,"title":"File:Kroos Elite 2 icon.png","missing":true,"known":false},
                {"ns":6,"title":"File:Kroos icon.png","imageinfo":[{"url":"https://arknights.wiki.gg/images/Kroos_icon.png?b7073f"}]}
            ]}}"#;
        let found = parse_imageinfo(json).unwrap();
        let url = Some("https://arknights.wiki.gg/images/Kroos_icon.png?b7073f".to_string());
        assert_eq!(found["File:Kroos icon.png"], url);
        assert_eq!(found["File:Kroos_icon.png"], url);
        assert_eq!(found["File:Kroos Elite 2 icon.png"], None);
    }

    #[test]
    fn picks_the_avatar_for_the_promotion() {
        let both = OperatorImages { icon: Some("a.png".into()), elite2_icon: Some("a_e2.png".into()) };
        assert_eq!(both.for_elite(1), Some("a.png"));
        assert_eq!(both.for_elite(2), Some("a_e2.png"));
        let base_only = OperatorImages { icon: Some("b.png".into()), elite2_icon: None };
        assert_eq!(base_only.for_elite(2), Some("b.png"));
        assert_eq!(OperatorImages::default().for_elite(0), None);
    }
}

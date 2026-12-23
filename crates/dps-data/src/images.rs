//! Operator avatars from the community wiki at <https://arknights.wiki.gg>.
//!
//! The wiki names avatar files after the operator's English name:
//! `File:Exusiai icon.png` (base art) and `File:Exusiai Elite 2 icon.png`
//! (Elite 2 art, 4-star and up). [`ImageKind::wiki_title`] builds those names,
//! [`imageinfo_url`] asks the wiki where up to [`TITLES_PER_QUERY`] of them
//! live, and [`parse_imageinfo`] reads the answer.
//!
//! Skins (outfits) are numbered in the order they came out:
//! `File:Exusiai Skin 1 icon.png`, `File:Exusiai Skin 2 icon.png` and so on.
//! How many there are isn't known beforehand, so the wiki is asked for every
//! file whose name starts with `Exusiai Skin ` and [`parse_skins`] keeps the
//! avatars: a new skin is found as soon as the wiki has it. The word "Skin"
//! straight after the name keeps `Ch'en` apart from `Ch'en the Holungday`.
//! [`avatars_url`] asks for all of an operator's avatars at once.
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
    /// Skins, in the order the wiki lists them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skins: Vec<String>,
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

/// A skin's avatar on the wiki.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinImage {
    /// What the wiki calls the skin: its number, `1` for the first.
    pub skin: String,
    /// Where to download the avatar.
    pub url: String,
}

/// The API URL that asks for all of an operator's avatars at once: where the
/// `titles` are stored (read the answer with [`parse_imageinfo`]) and which
/// skins there are (read the same answer with [`parse_skins`]).
pub fn avatars_url(name: &str, titles: &[String]) -> String {
    format!(
        "{}&list=allimages&ailimit=500&aiprop=url&aiprefix={}",
        imageinfo_url(titles),
        percent_encode(&skin_prefix(name))
    )
}

/// How the names of an operator's skin files start. The wiki leaves out the
/// quotes some names stand in ('Justice Knight').
fn skin_prefix(name: &str) -> String {
    format!("{} Skin ", name.trim_matches('\''))
}

/// Reads the skins from the answer to [`avatars_url`]. Other files about the
/// skins (the full art, videos, concept art) are left out.
pub fn parse_skins(json: &str, name: &str) -> Result<Vec<SkinImage>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Answer {
        query: Query,
    }
    #[derive(Deserialize)]
    struct Query {
        #[serde(default)]
        allimages: Vec<Image>,
    }
    #[derive(Deserialize)]
    struct Image {
        title: String,
        url: String,
    }

    let answer: Answer = serde_json::from_str(json)?;
    let start = format!("File:{}", skin_prefix(name));
    Ok(answer
        .query
        .allimages
        .into_iter()
        .filter_map(|image| {
            let skin = image.title.strip_prefix(&start)?.strip_suffix(" icon.png")?;
            is_skin(skin).then(|| SkinImage { skin: skin.to_owned(), url: image.url })
        })
        .collect())
}

/// Whether this can be what the wiki calls a skin. It becomes part of a file
/// name, so only plain letters and digits will do.
fn is_skin(skin: &str) -> bool {
    !skin.is_empty() && skin.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// File name to save a skin's avatar under, keyed by operator id.
pub fn skin_file_name(id: &str, skin: &str) -> String {
    format!("{id}_skin{skin}.png")
}

/// Whether a file in the images folder is the avatar of one of the
/// operator's skins.
pub fn is_skin_file(id: &str, file: &str) -> bool {
    file.strip_prefix(id)
        .and_then(|rest| rest.strip_prefix("_skin"))
        .and_then(|rest| rest.strip_suffix(".png"))
        .is_some_and(is_skin)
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
        let both = OperatorImages { icon: Some("a.png".into()), elite2_icon: Some("a_e2.png".into()), ..Default::default() };
        assert_eq!(both.for_elite(1), Some("a.png"));
        assert_eq!(both.for_elite(2), Some("a_e2.png"));
        let base_only = OperatorImages { icon: Some("b.png".into()), ..Default::default() };
        assert_eq!(base_only.for_elite(2), Some("b.png"));
        assert_eq!(OperatorImages::default().for_elite(0), None);
    }

    /// What the wiki answered for Ch'en, cut down: one missing title, and
    /// the art, video and concept art that share the skins' names.
    const CHEN: &str = r#"{"batchcomplete":true,"query":{
        "pages":[
            {"ns":6,"title":"File:Ch'en Elite 2 icon.png","missing":true},
            {"pageid":1,"ns":6,"title":"File:Ch'en icon.png","imageinfo":[{"url":"https://arknights.wiki.gg/images/Ch%27en_icon.png?1"}]}],
        "allimages":[
            {"name":"Ch'en_Skin_1.png","url":"https://arknights.wiki.gg/images/Ch%27en_Skin_1.png?e7fa5a","ns":6,"title":"File:Ch'en Skin 1.png"},
            {"name":"Ch'en_Skin_1.webm","url":"https://arknights.wiki.gg/images/Ch%27en_Skin_1.webm?5f69cd","ns":6,"title":"File:Ch'en Skin 1.webm"},
            {"name":"Ch'en_Skin_1_Concept_Art.png","url":"https://arknights.wiki.gg/images/Ch%27en_Skin_1_Concept_Art.png?5c2319","ns":6,"title":"File:Ch'en Skin 1 Concept Art.png"},
            {"name":"Ch'en_Skin_1_icon.png","url":"https://arknights.wiki.gg/images/Ch%27en_Skin_1_icon.png?3f4c82","ns":6,"title":"File:Ch'en Skin 1 icon.png"},
            {"name":"Ch'en_Skin_2_icon.png","url":"https://arknights.wiki.gg/images/Ch%27en_Skin_2_icon.png?6bb5cd","ns":6,"title":"File:Ch'en Skin 2 icon.png"}
        ]}}"#;

    #[test]
    fn asks_for_the_avatars_and_the_skins_at_once() {
        let url = avatars_url("Pozëmka", &["File:Pozëmka icon.png".into()]);
        assert!(url.contains("prop=imageinfo&iiprop=url&titles=File%3APoz%C3%ABmka%20icon.png&list=allimages"), "{url}");
        assert!(url.ends_with("&aiprefix=Poz%C3%ABmka%20Skin%20"), "{url}");
        // The space at the end keeps other operators whose names begin the
        // same way out.
        assert!(avatars_url("Ch'en", &[]).ends_with("&aiprefix=Ch%27en%20Skin%20"));
        assert!(avatars_url("'Justice Knight'", &[]).ends_with("&aiprefix=Justice%20Knight%20Skin%20"));
    }

    #[test]
    fn reads_the_skins_and_nothing_else() {
        let skins = parse_skins(CHEN, "Ch'en").unwrap();
        let names: Vec<&str> = skins.iter().map(|s| s.skin.as_str()).collect();
        assert_eq!(names, ["1", "2"]);
        assert_eq!(skins[0].url, "https://arknights.wiki.gg/images/Ch%27en_Skin_1_icon.png?3f4c82");
        // The same answer still tells where the other avatars are.
        let found = parse_imageinfo(CHEN).unwrap();
        assert!(found["File:Ch'en icon.png"].is_some());
        assert_eq!(found["File:Ch'en Elite 2 icon.png"], None);
    }

    #[test]
    fn an_operator_without_skins_has_none() {
        let json = r#"{"batchcomplete":true,"query":{"pages":[],"allimages":[]}}"#;
        assert_eq!(parse_skins(json, "Lancet-2").unwrap(), []);
        assert!(parse_skins("<html>", "Lancet-2").is_err());
    }

    #[test]
    fn leaves_out_other_operators_and_unsafe_names() {
        let json = r#"{"query":{"allimages":[
            {"title":"File:Ch'en the Holungday Skin 1 icon.png","url":"a"},
            {"title":"File:Ch'en Skin ../../x icon.png","url":"b"},
            {"title":"File:Ch'en Skin  icon.png","url":"c"}]}}"#;
        assert_eq!(parse_skins(json, "Ch'en").unwrap(), []);
    }

    #[test]
    fn names_skin_files_by_operator() {
        assert_eq!(skin_file_name("char_010_chen", "2"), "char_010_chen_skin2.png");
        assert!(is_skin_file("char_010_chen", "char_010_chen_skin2.png"));
        for other in ["char_010_chen.png", "char_010_chen_e2.png", "char_010_chen2_skin1.png", "char_010_chen_skin2.7.part"] {
            assert!(!is_skin_file("char_010_chen", other), "{other}");
        }
    }
}

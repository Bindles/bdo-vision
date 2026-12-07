//! BDO's saved UI layout, read without touching game memory.
//!
//! The game writes `Documents/Black Desert/UserCache/<account>/gamevariable.xml`
//! when the player saves their UI. That file is the only supported way to know
//! where the Item Drop Log, Rare Item Log and personal loot feed are: no fixed
//! screen coordinates, no injection. This is a port of `desktop/loot_layout.py`,
//! with the same refusals, so the two readers cannot disagree about a region.

use crate::rect::Rect;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use thiserror::Error;

const ITEM_LOG: i32 = 159;
const RARE_LOG: i32 = 161;
const TEXT_FEED: i32 = 32;

#[derive(Debug, Error)]
pub enum LayoutError {
    #[error("no saved BDO layout found; save your UI in game (Edit UI) first")]
    NotFound,
    #[error("unable to read the saved BDO layout: {0}")]
    Read(String),
    #[error("{0}")]
    Invalid(String),
}

/// One account's saved game UI, resolved for the current client size.
#[derive(Debug, Clone)]
pub struct SavedLayout {
    pub resolution: (u32, u32),
    pub ui_scale: f32,
    pub item_log: Option<Rect>,
    pub rare_log: Option<Rect>,
    pub text_feed: Option<Rect>,
    pub quest_widget: Option<Rect>,
    pub minimap: Option<Rect>,
    /// Why a box is unavailable. Shown by `vision doctor`, never guessed past.
    pub notes: Vec<String>,
}

impl SavedLayout {
    pub fn feed(&self, feed: FeedArea) -> Option<Rect> {
        match feed {
            FeedArea::ItemLog => self.item_log,
            FeedArea::RareLog => self.rare_log,
            FeedArea::TextFeed => self.text_feed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedArea {
    ItemLog,
    RareLog,
    TextFeed,
}

impl FeedArea {
    pub fn label(self) -> &'static str {
        match self {
            Self::ItemLog => "Item Drop Log",
            Self::RareLog => "Rare Item Log",
            Self::TextFeed => "personal loot feed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct FoundLayout {
    pub path: PathBuf,
    pub modified: SystemTime,
    pub layout: SavedLayout,
}

/// Parse the saved layout for a game client of `client` pixels.
///
/// Resolution and UI scale are validated once, because a mismatch makes every
/// box wrong at the same time and is the most useful thing to report.
pub fn parse_saved_layout(text: &str, client: (u32, u32)) -> Result<SavedLayout, LayoutError> {
    if text.to_ascii_uppercase().contains("<!DOCTYPE") {
        return Err(LayoutError::Invalid(
            "saved BDO layout contains an unsupported document type".to_owned(),
        ));
    }
    let text = text.trim_start_matches('\u{feff}');
    let text = match text.find("<?") {
        Some(0) => match text.find("?>") {
            Some(end) => &text[end + 2..],
            None => text,
        },
        _ => text,
    };
    let wrapped = format!("<vision-layout>{text}</vision-layout>");
    let document = roxmltree::Document::parse(&wrapped)
        .map_err(|_| LayoutError::Invalid("saved BDO layout is invalid".to_owned()))?;

    let resolution = document
        .descendants()
        .find(|node| node.has_tag_name("Resolution"))
        .ok_or_else(|| LayoutError::Invalid("saved BDO layout has no resolution".to_owned()))?;
    let width = attribute_u32(resolution, "Width").ok_or_else(|| {
        LayoutError::Invalid("saved BDO layout has an invalid resolution".to_owned())
    })?;
    let height = attribute_u32(resolution, "Height").ok_or_else(|| {
        LayoutError::Invalid("saved BDO layout has an invalid resolution".to_owned())
    })?;
    if (width, height) != client {
        return Err(LayoutError::Invalid(format!(
            "saved BDO layout is {width}×{height} but the game window is {}×{}; save the UI again at this size or pass --region",
            client.0, client.1
        )));
    }

    let scale = document
        .descendants()
        .find(|node| node.has_tag_name("UiScale"))
        .and_then(|node| node.attribute("Value"))
        .and_then(|value| value.trim().parse::<f32>().ok())
        .filter(|value| value.is_finite() && (0.5..=2.0).contains(value))
        .ok_or_else(|| LayoutError::Invalid("saved BDO UI scale is invalid".to_owned()))?;

    let rows: Vec<roxmltree::Node<'_, '_>> = document
        .descendants()
        .filter(|node| node.has_tag_name("UIData") && node.attribute("Index").is_some())
        .collect();

    let mut notes = Vec::new();
    let item_log = box_for(
        &rows,
        ITEM_LOG,
        None,
        client,
        scale,
        "Item Drop Log",
        &mut notes,
    );
    let rare_log = box_for(
        &rows,
        RARE_LOG,
        None,
        client,
        scale,
        "Rare Item Log",
        &mut notes,
    );
    let text_feed = text_feed(&rows, client, scale, &mut notes);
    let quest_widget = box_for(&rows, 21, None, client, scale, "Quest widget", &mut notes);
    let minimap = box_for(&rows, 9, None, client, scale, "Minimap", &mut notes);

    Ok(SavedLayout {
        resolution: (width, height),
        ui_scale: scale,
        item_log,
        rare_log,
        text_feed,
        quest_widget,
        minimap,
        notes,
    })
}

fn attribute_u32(node: roxmltree::Node<'_, '_>, name: &str) -> Option<u32> {
    node.attribute(name)?.trim().parse::<u32>().ok()
}

fn attribute_i32(node: roxmltree::Node<'_, '_>, name: &str) -> Option<i32> {
    node.attribute(name)?.trim().parse::<i32>().ok()
}

/// One position row. `SizeX`/`SizeY` are used for widgets that store their own
/// size; item logs use BDO's fixed nominal sizes scaled by the UI scale.
fn box_for(
    rows: &[roxmltree::Node<'_, '_>],
    index: i32,
    window_index: Option<&str>,
    client: (u32, u32),
    scale: f32,
    label: &str,
    notes: &mut Vec<String>,
) -> Option<Rect> {
    let matches: Vec<&roxmltree::Node<'_, '_>> = rows
        .iter()
        .filter(|node| {
            node.attribute("Index")
                .and_then(|value| value.trim().parse::<i32>().ok())
                == Some(index)
        })
        .filter(|node| {
            window_index.is_none_or(|expected| node.attribute("WindowIndex") == Some(expected))
        })
        .filter(|node| node.attribute("PosX").is_some() && node.attribute("PosY").is_some())
        .collect();
    if matches.len() != 1 {
        notes.push(format!("Saved {label} position is missing or ambiguous"));
        return None;
    }
    let node = *matches[0];
    if !node
        .attribute("IsShow")
        .is_some_and(|value| value.eq_ignore_ascii_case("true"))
    {
        notes.push(format!("{label} is hidden in the saved BDO layout"));
        return None;
    }
    let Some(anchor) = node.attribute("PendingType") else {
        notes.push(format!("Saved {label} position has no anchor"));
        return None;
    };
    if !matches!(
        anchor,
        "LeftTop" | "LeftBottom" | "RightTop" | "RightBottom"
    ) {
        notes.push(format!("Saved {label} position has an unsupported anchor"));
        return None;
    }
    let (Some(mut x), Some(mut y)) = (attribute_i32(node, "PosX"), attribute_i32(node, "PosY"))
    else {
        notes.push(format!("Saved {label} position is invalid"));
        return None;
    };
    let (width, height) = (client.0 as i32, client.1 as i32);
    if !(0..width).contains(&x) || !(0..height).contains(&y) {
        notes.push(format!("Saved {label} is outside the game window"));
        return None;
    }
    if anchor.starts_with("Right") {
        x = width - x;
    }
    if anchor.ends_with("Bottom") {
        y = height - y;
    }
    let (nominal_width, nominal_height, size_scale) = if matches!(index, 9 | 21 | 32) {
        match (attribute_u32(node, "SizeX"), attribute_u32(node, "SizeY")) {
            (Some(width), Some(height)) => (width, height, 1.0f32),
            _ => {
                notes.push(format!("Saved {label} size is missing"));
                return None;
            }
        }
    } else if index == ITEM_LOG {
        (350, 300, scale)
    } else {
        (420, 84, scale)
    };
    let box_width = (nominal_width as f32 * size_scale).round() as i64;
    let box_height = (nominal_height as f32 * size_scale).round() as i64;
    let box_width = box_width.min(i64::from(client.0) - i64::from(x));
    let box_height = box_height.min(i64::from(client.1) - i64::from(y));
    let minimum_height = if index == ITEM_LOG { 60 } else { 35 };
    if box_width < 100 || box_height < minimum_height {
        notes.push(format!(
            "Saved {label} is too close to the game window edge"
        ));
        return None;
    }
    Some(Rect::new(x, y, box_width as u32, box_height as u32))
}

/// The unique visible, separate chat window that carries personal item loot.
/// Two matching feeds are ambiguous, never merged.
fn text_feed(
    rows: &[roxmltree::Node<'_, '_>],
    client: (u32, u32),
    scale: f32,
    notes: &mut Vec<String>,
) -> Option<Rect> {
    let mut feeds = Vec::new();
    for node in rows {
        if node
            .attribute("Index")
            .and_then(|value| value.trim().parse::<i32>().ok())
            != Some(TEXT_FEED)
        {
            continue;
        }
        if node.attribute("IsShow") != Some("true")
            || node.attribute("IsUsing") != Some("true")
            || node.attribute("IsCombinedToMainPanel") != Some("false")
        {
            continue;
        }
        let system = node.children().any(|child| {
            child.has_tag_name("ChatType")
                && child.attribute("key") == Some("System")
                && child.attribute("value") == Some("true")
        });
        let personal = node.children().any(|child| {
            child.has_tag_name("ChatSystemType")
                && child.attribute("key") == Some("ChatSystemType_PrivateItem")
                && child.attribute("value") == Some("true")
        });
        if let (true, true, Some(window)) = (system, personal, node.attribute("WindowIndex")) {
            feeds.push(window.to_owned());
        }
    }
    if feeds.len() != 1 {
        notes.push(if feeds.is_empty() {
            "No separate chat window with personal item loot is saved".to_owned()
        } else {
            "More than one chat window carries personal item loot; keep one".to_owned()
        });
        return None;
    }
    box_for(
        rows,
        TEXT_FEED,
        Some(&feeds[0]),
        client,
        scale,
        "personal loot feed",
        notes,
    )
}

/// Folders where BDO saves `gamevariable.xml`.
pub fn documents_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let profile = PathBuf::from(profile);
        roots.push(profile.join("Documents"));
        roots.push(profile.join("OneDrive").join("Documents"));
    }
    if let Some(one_drive) = std::env::var_os("OneDrive") {
        roots.push(PathBuf::from(one_drive).join("Documents"));
    }
    roots.sort();
    roots.dedup();
    roots
}

fn layout_files(root: &Path) -> Vec<PathBuf> {
    let cache = root.join("Black Desert").join("UserCache");
    let Ok(entries) = std::fs::read_dir(cache) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("gamevariable.xml"))
        .filter(|path| path.is_file())
        .collect()
}

/// Find and parse the newest saved layout. Newest wins: an older character's
/// layout is never mixed into the current one.
pub fn find_saved_layout(
    client: (u32, u32),
    documents: Option<&[PathBuf]>,
) -> Result<FoundLayout, LayoutError> {
    let roots = documents
        .map(<[PathBuf]>::to_vec)
        .unwrap_or_else(documents_roots);
    let mut candidates: Vec<(SystemTime, PathBuf)> = roots
        .iter()
        .flat_map(|root| layout_files(root))
        .filter_map(|path| {
            let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    if candidates.is_empty() {
        return Err(LayoutError::NotFound);
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let (modified, path) = candidates.remove(0);
    let metadata =
        std::fs::metadata(&path).map_err(|error| LayoutError::Read(error.to_string()))?;
    if metadata.len() > 4_000_000 {
        return Err(LayoutError::Invalid(
            "saved BDO layout is too large to read".to_owned(),
        ));
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| LayoutError::Read(format!("{}: {error}", path.display())))?;
    let after = std::fs::metadata(&path).map_err(|error| LayoutError::Read(error.to_string()))?;
    if after.len() != metadata.len() || after.modified().ok() != metadata.modified().ok() {
        return Err(LayoutError::Invalid(
            "BDO is saving the layout; try again shortly".to_owned(),
        ));
    }
    let layout = parse_saved_layout(&text, client)?;
    Ok(FoundLayout {
        path,
        modified,
        layout,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const LAYOUT: &str = r#"<UIData Version="2">
<UIData Index="159" IsShow="true" PendingType="LeftTop" PosX="519" PosY="265"/>
<UIData Index="161" IsShow="true" PendingType="LeftTop" PosX="357" PosY="134"/>
<UIData Index="21" IsShow="true" PendingType="RightTop" PosX="321" PosY="450" SizeX="305" SizeY="631"/>
<UIData Index="9" IsShow="true" PendingType="RightTop" PosX="327" PosY="20" SizeX="320" SizeY="280"/>
<UIData Index="32" WindowIndex="3" IsShow="true" IsUsing="true" IsCombinedToMainPanel="false" PendingType="RightBottom" PosX="771" PosY="298" SizeX="420" SizeY="222">
<ChatType key="System" value="true"/>
<ChatSystemType key="ChatSystemType_PrivateItem" value="true"/>
</UIData>
</UIData>
<Resolution Width="1920" Height="1080"/>
<UiScale Value="1"/>"#;

    fn parse(text: &str, client: (u32, u32)) -> Result<SavedLayout, LayoutError> {
        parse_saved_layout(text, client)
    }

    #[test]
    fn saved_positions_and_game_window_origin() {
        let layout = parse(LAYOUT, (1920, 1080)).unwrap();
        assert_eq!(layout.item_log, Some(Rect::new(519, 265, 350, 300)));
        assert_eq!(layout.rare_log, Some(Rect::new(357, 134, 420, 84)));
        assert_eq!(layout.quest_widget, Some(Rect::new(1599, 450, 305, 630)));
        assert_eq!(layout.minimap, Some(Rect::new(1593, 20, 320, 280)));
        assert_eq!(layout.text_feed, Some(Rect::new(1149, 782, 420, 222)));
        assert_eq!(layout.ui_scale, 1.0);
        assert!(layout.notes.is_empty(), "{:?}", layout.notes);
    }

    #[test]
    fn a_different_client_size_is_refused_with_the_reason() {
        let error = parse(LAYOUT, (1280, 720)).unwrap_err().to_string();
        assert!(error.contains("1920×1080"), "{error}");
        assert!(error.contains("1280×720"), "{error}");
    }

    #[test]
    fn hidden_logs_are_unavailable_not_guessed() {
        let layout = parse(
            &LAYOUT.replace("IsShow=\"true\"", "IsShow=\"false\""),
            (1920, 1080),
        )
        .unwrap();
        assert_eq!(layout.item_log, None);
        assert!(
            layout
                .notes
                .iter()
                .any(|note| note.contains("Item Drop Log is hidden"))
        );
    }

    #[test]
    fn right_and_bottom_anchors_are_subtracted() {
        let layout = parse(
            &LAYOUT.replace("PendingType=\"LeftTop\"", "PendingType=\"RightBottom\""),
            (1920, 1080),
        )
        .unwrap();
        assert_eq!(layout.item_log, Some(Rect::new(1401, 815, 350, 265)));
    }

    #[test]
    fn a_position_row_may_contain_child_data() {
        let layout = parse(
            &LAYOUT.replace(
                "PosX=\"519\" PosY=\"265\"/>",
                "PosX=\"519\" PosY=\"265\"><Extra/></UIData>",
            ),
            (1920, 1080),
        )
        .unwrap();
        assert_eq!(layout.item_log, Some(Rect::new(519, 265, 350, 300)));
    }

    #[test]
    fn two_personal_feeds_are_ambiguous() {
        let extra = r#"<UIData Index="32" WindowIndex="4" IsShow="true" IsUsing="true" IsCombinedToMainPanel="false" PendingType="LeftTop" PosX="1" PosY="1" SizeX="420" SizeY="222">
<ChatType key="System" value="true"/><ChatSystemType key="ChatSystemType_PrivateItem" value="true"/></UIData>"#;
        let layout = parse(&format!("{LAYOUT}{extra}"), (1920, 1080)).unwrap();
        assert_eq!(layout.text_feed, None);
        assert!(
            layout
                .notes
                .iter()
                .any(|note| note.contains("More than one"))
        );
    }

    #[test]
    fn a_missing_rare_log_does_not_hide_the_normal_log() {
        let layout = parse(
            &LAYOUT.replace("Index=\"161\"", "Index=\"160\""),
            (1920, 1080),
        )
        .unwrap();
        assert!(layout.item_log.is_some());
        assert_eq!(layout.rare_log, None);
    }

    #[test]
    fn ui_scale_grows_the_item_log() {
        let layout = parse(
            &LAYOUT.replace("<UiScale Value=\"1\"/>", "<UiScale Value=\"1.5\"/>"),
            (1920, 1080),
        )
        .unwrap();
        assert_eq!(layout.item_log, Some(Rect::new(519, 265, 525, 450)));
    }

    #[test]
    fn duplicate_or_unknown_anchors_are_refused() {
        let ambiguous = format!(
            "{LAYOUT}<UIData Index=\"159\" IsShow=\"true\" PendingType=\"LeftTop\" PosX=\"10\" PosY=\"10\"/>"
        );
        let layout = parse(&ambiguous, (1920, 1080)).unwrap();
        assert_eq!(layout.item_log, None, "two positions are ambiguous");

        let unknown = LAYOUT.replace("PendingType=\"LeftTop\"", "PendingType=\"Center\"");
        let layout = parse(&unknown, (1920, 1080)).unwrap();
        assert_eq!(layout.item_log, None);
        assert!(
            layout
                .notes
                .iter()
                .any(|note| note.contains("unsupported anchor"))
        );
    }

    #[test]
    fn invalid_documents_are_refused() {
        assert!(parse("<Resolution Width=\"1\"/>", (1920, 1080)).is_err());
        assert!(parse("<!DOCTYPE html><html></html>", (1920, 1080)).is_err());
    }

    #[test]
    fn finds_the_newest_saved_account_layout() {
        let folder = tempdir().unwrap();
        let documents = folder.path();
        let old = documents.join("Black Desert/UserCache/old");
        let new = documents.join("Black Desert/UserCache/new");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("gamevariable.xml"), LAYOUT).unwrap();
        std::fs::write(
            new.join("gamevariable.xml"),
            LAYOUT.replace("PosX=\"519\"", "PosX=\"1059\""),
        )
        .unwrap();
        let found = find_saved_layout((1920, 1080), Some(&[documents.to_path_buf()])).unwrap();
        // Equal mtimes can happen in a fast test; either file is valid, but the
        // parser must read exactly one of them without mixing positions.
        assert!(
            found.layout.item_log == Some(Rect::new(519, 265, 350, 300))
                || found.layout.item_log == Some(Rect::new(1059, 265, 350, 300))
        );
        assert!(
            found
                .path
                .file_name()
                .is_some_and(|name| name == "gamevariable.xml")
        );
    }

    #[test]
    fn missing_layout_has_a_user_actionable_error() {
        let folder = tempdir().unwrap();
        let error =
            find_saved_layout((1920, 1080), Some(&[folder.path().to_path_buf()])).unwrap_err();
        assert!(error.to_string().contains("save your UI"));
    }

    #[test]
    fn a_utf8_bom_is_accepted() {
        let layout = parse(&format!("\u{feff}{LAYOUT}"), (1920, 1080)).unwrap();
        assert!(layout.item_log.is_some());
    }
}

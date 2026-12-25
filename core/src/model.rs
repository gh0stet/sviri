/// What a list needs to draw a track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    /// Identifies the cover. Tracks with the same picture share a key.
    pub art_key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    Title,
    /// Artist, then album, then disc and track number.
    Artist,
    /// Album, then disc and track number.
    Album,
    /// Newest first.
    RecentlyAdded,
}

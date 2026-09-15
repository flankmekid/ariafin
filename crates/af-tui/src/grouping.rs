//! Folds artist credits like "X feat. Y" or "X, Y" into a single Artists-tab
//! entry for the main artist, and hides credits that own no albums.

use std::collections::{HashMap, HashSet};
use af_core::types::{Album, Artist, ArtistId};

/// One row in the Artists tab: a main artist plus every credit folded into it.
#[derive(Debug, Clone)]
pub struct ArtistGroup {
    pub name:        String,
    pub artist_ids:  Vec<ArtistId>,
    pub album_count: usize,
}

impl ArtistGroup {
    pub fn owns(&self, album: &Album) -> bool {
        album.artist_id.as_ref().is_some_and(|id| self.artist_ids.contains(id))
    }
}

/// Markers that always introduce a featured artist (matched case-insensitively).
const FEAT_MARKERS: &[&str] = &[" feat. ", " feat ", " ft. ", " featuring ", "(feat", "[feat", "(ft.", "[ft."];

/// Separators that only split a credit when the part before them is itself an
/// artist in the library, so band names like "MYTH & ROID" stay intact.
const SEPARATORS: &[&str] = &[", ", " & ", " x ", " with ", " and ", " / ", "; "];

/// The main artist of a credit. `known` holds every artist name, ASCII-lowercased.
pub fn primary_name(name: &str, known: &HashSet<String>) -> String {
    let name  = name.trim();
    // ASCII lowercasing keeps byte offsets valid for slicing `name`.
    let lower = name.to_ascii_lowercase();

    let mut end = FEAT_MARKERS.iter()
        .filter_map(|m| lower.find(m))
        .min()
        .unwrap_or(name.len());

    let head = &lower[..end];
    if let Some(split) = SEPARATORS.iter()
        .flat_map(|sep| head.match_indices(sep).map(|(i, _)| i))
        .filter(|&i| known.contains(head[..i].trim()))
        .min()
    {
        end = split;
    }

    let primary = name[..end].trim();
    if primary.is_empty() { name.to_string() } else { primary.to_string() }
}

/// Group `artists` (already sorted) by main artist, keeping the sort order.
pub fn group_artists(artists: &[Artist], albums: &[Album]) -> Vec<ArtistGroup> {
    let known: HashSet<String> = artists.iter()
        .map(|a| a.name.trim().to_ascii_lowercase())
        .collect();

    let mut groups: Vec<ArtistGroup> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    for artist in artists {
        let primary = primary_name(&artist.name, &known);
        let i = *by_key.entry(primary.to_ascii_lowercase()).or_insert_with(|| {
            groups.push(ArtistGroup { name: primary.clone(), artist_ids: Vec::new(), album_count: 0 });
            groups.len() - 1
        });
        // Label the group with the main artist's own spelling when it has an entry.
        if primary.len() == artist.name.trim().len() {
            groups[i].name = primary;
        }
        groups[i].artist_ids.push(artist.id.clone());
    }

    let owner: HashMap<&ArtistId, usize> = groups.iter().enumerate()
        .flat_map(|(i, g)| g.artist_ids.iter().map(move |id| (id, i)))
        .collect();
    let mut counts = vec![0; groups.len()];
    for album in albums {
        if let Some(&i) = album.artist_id.as_ref().and_then(|id| owner.get(id)) {
            counts[i] += 1;
        }
    }
    for (group, count) in groups.iter_mut().zip(counts) {
        group.album_count = count;
    }

    // Credits without albums of their own (featured artists, "Ye" next to
    // "Kanye West") are reachable through the main artist's albums. Keep
    // everything until the album list has loaded.
    if !albums.is_empty() {
        groups.retain(|g| g.album_count > 0);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use af_core::types::AlbumId;

    fn artist(id: &str, name: &str) -> Artist {
        Artist { id: ArtistId(id.into()), name: name.into(), sort_name: None, album_count: 0, cover_art_id: None }
    }

    fn album(id: &str, artist_id: &str) -> Album {
        Album {
            id: AlbumId(id.into()), title: id.into(), sort_title: None,
            artist_id: Some(ArtistId(artist_id.into())), artist_name: None,
            year: None, track_count: 0, duration_secs: None, cover_art_id: None, genre: None,
            date_added: None,
        }
    }

    fn known(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| n.to_ascii_lowercase()).collect()
    }

    #[test]
    fn strips_featured_artists() {
        let k = known(&[]);
        assert_eq!(primary_name("Bring Me The Horizon feat. Amy Lee", &k), "Bring Me The Horizon");
        assert_eq!(primary_name("Eminem Feat. Dr. Dre", &k), "Eminem");
        assert_eq!(primary_name("Ice Nine Kills Feat. Brandon Saller & Ryan Kirby", &k), "Ice Nine Kills");
        assert_eq!(primary_name("Artist (ft. Someone)", &k), "Artist");
    }

    #[test]
    fn splits_collaborations_only_on_known_artists() {
        let k = known(&["Bring Me The Horizon", "Coldplay", "Aimer", "MYTH & ROID"]);
        assert_eq!(primary_name("Bring Me The Horizon, YUNGBLUD", &k), "Bring Me The Horizon");
        assert_eq!(primary_name("Coldplay x BTS", &k), "Coldplay");
        assert_eq!(primary_name("Aimer with Vaundy", &k), "Aimer");
        assert_eq!(primary_name("MYTH & ROID", &k), "MYTH & ROID");
        assert_eq!(primary_name("Tyler, The Creator", &k), "Tyler, The Creator");
    }

    #[test]
    fn groups_credits_under_main_artist_and_hides_albumless() {
        let artists = vec![
            artist("bmth", "Bring Me The Horizon"),
            artist("bmth-amy", "Bring Me The Horizon feat. Amy Lee"),
            artist("bmth-yung", "Bring Me The Horizon, YUNGBLUD"),
            artist("coldplay-bts", "Coldplay x BTS"),
            artist("kanye", "Kanye West"),
            artist("ye", "Ye"),
        ];
        let albums = vec![
            album("post-human", "bmth"),
            album("single", "bmth-amy"),
            album("my-universe", "coldplay-bts"),
            album("bully", "kanye"),
        ];

        let groups = group_artists(&artists, &albums);
        let rows: Vec<(&str, usize)> = groups.iter().map(|g| (g.name.as_str(), g.album_count)).collect();
        assert_eq!(rows, vec![("Bring Me The Horizon", 2), ("Coldplay x BTS", 1), ("Kanye West", 1)]);
        assert_eq!(groups[0].artist_ids.len(), 3);
        assert!(groups[0].owns(&albums[1]));
    }

    #[test]
    fn keeps_every_artist_before_albums_load() {
        let artists = vec![artist("kanye", "Kanye West"), artist("ye", "Ye")];
        assert_eq!(group_artists(&artists, &[]).len(), 2);
    }
}

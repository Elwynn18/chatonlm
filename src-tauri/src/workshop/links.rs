//! Liens et fichiers audio ou vidéo donnés à la création d'un projet de
//! l'Atelier : validation d'une adresse, nature proposée (page à lire, ou
//! vidéo à transcrire), fichier reconnu comme média. Logique pure, commune à
//! Linux et Windows (aucun accès au disque ni au réseau ici).

use std::path::Path;

use super::pipeline::types::{Link, MediaFile, SourceKind};
use crate::transcription::{is_media_name, ytdlp};

/// Liens au plus par projet.
pub const MAX_LINKS: usize = 8;

/// Fichiers audio ou vidéo au plus par projet.
pub const MAX_MEDIA: usize = 8;

/// Sites de vidéos et de sons connus (le site lui-même et ses
/// sous-domaines) : une adresse qui y mène est proposée comme vidéo. Tout
/// autre site reste proposé comme page ; l'utilisateur peut changer.
const MEDIA_SITES: &[&str] = &[
    "youtube.com",
    "youtube-nocookie.com",
    "youtu.be",
    "vimeo.com",
    "dailymotion.com",
    "dai.ly",
    "twitch.tv",
    "tiktok.com",
    "soundcloud.com",
    "bilibili.com",
    "rumble.com",
    "odysee.com",
];

/// Adresse vérifiée et normalisée (http ou https, un hôte, sans identifiants,
/// sans espace ; mêmes règles que l'outil Transcription) ; `None` : refusée.
pub(crate) fn normalize(url: &str) -> Option<String> {
    ytdlp::check_address(url).ok()
}

/// Nature proposée pour une adresse : `Media` pour une vidéo ou un son d'un
/// site connu, ou une adresse qui finit par une extension audio ou vidéo ;
/// `Page` sinon. `None` : adresse refusée.
pub(crate) fn kind_of(url: &str) -> Option<SourceKind> {
    let normal = normalize(url)?;
    let parsed = url::Url::parse(&normal).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let path = parsed.path();
    let on = |site: &str| {
        host == site
            || host
                .strip_suffix(site)
                .is_some_and(|rest| rest.ends_with('.'))
    };
    let media = if is_media_name(path.rsplit('/').next().unwrap_or_default()) {
        true
    } else if on("youtube.com") || on("youtube-nocookie.com") {
        // Une vidéo, pas une chaîne ni l'accueil.
        ["/watch", "/shorts/", "/live/", "/embed/", "/v/"]
            .iter()
            .any(|start| path.starts_with(start))
    } else {
        MEDIA_SITES.iter().any(|site| on(site)) && !path.trim_matches('/').is_empty()
    };
    Some(if media {
        SourceKind::Media
    } else {
        SourceKind::Page
    })
}

/// Liens d'un nouveau projet, vérifiés : adresses normalisées, doublons
/// retirés (même adresse : le premier reste), nature `Page` ou `Media`.
/// Erreur : l'adresse refusée, telle que donnée (pas une adresse http(s)
/// utilisable, ou nature qui n'est pas celle d'un lien).
pub(crate) fn checked(links: &[Link]) -> Result<Vec<Link>, String> {
    let mut kept: Vec<Link> = Vec::new();
    for link in links {
        let refused = || link.url.trim().to_owned();
        if link.kind == SourceKind::File {
            return Err(refused());
        }
        let url = normalize(&link.url).ok_or_else(refused)?;
        if kept.iter().all(|known| known.url != url) {
            kept.push(Link {
                url,
                kind: link.kind,
            });
        }
    }
    Ok(kept)
}

/// Fichier audio ou vidéo d'après son chemin : chemin absolu, extension d'un
/// média ; son nom est celui du fichier. `None` : ce n'est pas un média
/// (aucun accès au disque : l'existence se vérifie à part).
pub(crate) fn media_file(path: &str) -> Option<MediaFile> {
    let name = Path::new(path).file_name()?.to_string_lossy().into_owned();
    (Path::new(path).is_absolute() && is_media_name(&name)).then(|| MediaFile {
        name,
        path: path.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(url: &str, kind: SourceKind) -> Link {
        Link {
            url: url.into(),
            kind,
        }
    }

    #[test]
    fn only_plain_web_addresses_are_accepted() {
        assert_eq!(
            normalize("  https://Example.org/a b".trim()).as_deref(),
            None,
            "space inside"
        );
        assert_eq!(
            normalize(" https://Example.org/article?x=1 ").as_deref(),
            Some("https://example.org/article?x=1")
        );
        assert_eq!(
            normalize("http://example.org").as_deref(),
            Some("http://example.org/")
        );
        for bad in [
            "",
            "example.org/article",
            "ftp://example.org/a",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://",
            "https://user:secret@example.org/",
            "--exec=evil",
            "https://example.org/\nhttps://other.org",
        ] {
            assert_eq!(normalize(bad), None, "{bad}");
            assert_eq!(kind_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_known_video_address_is_proposed_as_media() {
        for media in [
            "https://www.youtube.com/watch?v=abc",
            "https://youtube.com/shorts/abc",
            "https://m.youtube.com/watch?v=abc",
            "https://music.youtube.com/watch?v=abc",
            "https://youtu.be/abc",
            "https://vimeo.com/123456",
            "https://player.vimeo.com/video/123456",
            "https://www.dailymotion.com/video/x8abc",
            "https://soundcloud.com/artist/track",
            "https://example.org/podcasts/episode-12.MP3",
            "https://example.org/talk.mp4?download=1",
        ] {
            assert_eq!(kind_of(media), Some(SourceKind::Media), "{media}");
        }
        for page in [
            "https://example.org/article",
            "https://www.youtube.com/",
            "https://www.youtube.com/@channel",
            "https://vimeo.com/",
            "https://notyoutube.com/watch?v=abc",
            "https://youtube.com.evil.example/watch?v=abc",
            "https://example.org/watch?v=abc",
            "https://example.org/report.pdf",
            "https://example.org/mp3",
        ] {
            assert_eq!(kind_of(page), Some(SourceKind::Page), "{page}");
        }
    }

    #[test]
    fn links_are_normalised_and_deduplicated() {
        let links = [
            link(" https://Example.org/a ", SourceKind::Page),
            link("https://youtu.be/abc", SourceKind::Media),
            link("https://example.org/a", SourceKind::Media),
        ];
        assert_eq!(
            checked(&links),
            Ok(vec![
                link("https://example.org/a", SourceKind::Page),
                link("https://youtu.be/abc", SourceKind::Media),
            ])
        );
        assert_eq!(
            checked(&[
                link("https://example.org/a", SourceKind::Page),
                link(" example.org ", SourceKind::Page)
            ]),
            Err("example.org".into())
        );
        assert_eq!(
            checked(&[link("https://example.org", SourceKind::File)]),
            Err("https://example.org".into())
        );
    }

    #[test]
    fn a_media_file_is_known_by_its_extension() {
        let root = if cfg!(windows) {
            "C:\\Users\\u"
        } else {
            "/home/u"
        };
        let sep = std::path::MAIN_SEPARATOR;
        let path = format!("{root}{sep}Cours du lundi.MP3");
        assert_eq!(
            media_file(&path),
            Some(MediaFile {
                name: "Cours du lundi.MP3".into(),
                path: path.clone(),
            })
        );
        for other in [
            format!("{root}{sep}notes.pdf"),
            format!("{root}{sep}photo.png"),
            format!("{root}{sep}mp3"),
            "cours.mp3".to_owned(),
            String::new(),
        ] {
            assert_eq!(media_file(&other), None, "{other}");
        }
        assert!(is_media_name("a.webm"));
        assert!(!is_media_name("a.webm.txt"));
    }
}

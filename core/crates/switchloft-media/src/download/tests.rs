//! What downloads at once (spec M3-12, R3).

use super::*;

/// R3: images, stickers, voice notes and documents come at once, up to
/// 5 MiB.
#[test]
fn images_stickers_voice_and_documents_come_at_once_up_to_5_mib() {
    assert_eq!(EAGER_LIMIT, 5 * 1024 * 1024);
    for (kind, mime) in [
        (MediaKind::Image, Some("image/jpeg")),
        (MediaKind::Sticker, Some("image/webp")),
        (MediaKind::Voice, Some("audio/ogg; codecs=opus")),
        (MediaKind::Document, Some("application/pdf")),
        (MediaKind::Document, None),
    ] {
        for auto_video in [false, true] {
            assert_eq!(
                eager(kind, mime, auto_video),
                Eager::Capped(EAGER_LIMIT),
                "{kind:?} {mime:?}"
            );
        }
    }
}

/// R3: `audio/ogg` is a voice note even without Opus named; other audio
/// waits.
#[test]
fn ogg_audio_is_a_voice_note_and_other_audio_waits() {
    assert_eq!(
        eager(MediaKind::Audio, Some("audio/ogg"), false),
        Eager::Capped(EAGER_LIMIT)
    );
    assert_eq!(
        eager(MediaKind::Audio, Some("Audio/OGG; codecs=vorbis"), false),
        Eager::Capped(EAGER_LIMIT)
    );
    assert_eq!(
        eager(MediaKind::Audio, Some("audio/mpeg"), false),
        Eager::No
    );
    assert_eq!(eager(MediaKind::Audio, None, true), Eager::No);
}

/// R3: video waits, unless the setting lets it come at once, and then
/// without the 5 MiB limit.
#[test]
fn video_waits_unless_the_setting_says_otherwise() {
    assert_eq!(eager(MediaKind::Video, Some("video/mp4"), false), Eager::No);
    assert_eq!(
        eager(MediaKind::Video, Some("video/mp4"), true),
        Eager::Uncapped
    );
}

/// Media this build can't tell waits.
#[test]
fn other_media_waits() {
    for auto_video in [false, true] {
        assert_eq!(eager(MediaKind::Other, None, auto_video), Eager::No);
    }
}

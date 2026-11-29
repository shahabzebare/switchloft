import 'package:flutter/foundation.dart';

// Spec P0-13 (#14): the bundled color emoji font, for flags on Windows.

/// The bundled emoji font's family: country flags only, from Noto Color
/// Emoji's bitmap (CBDT) flags-only build (see docs/spikes/P0-13-rtl-emoji.md).
const String emojiFontFamily = 'NotoColorEmojiFlags';

/// Font families to fall back to for emoji (plan §5.4, R4). On Windows, the
/// bundled flags font, because Windows' own emoji font has no country flags.
/// Elsewhere none: macOS and Linux draw every emoji with the system font.
///
/// Reads [defaultTargetPlatform], so tests can override the platform.
List<String> emojiFontFallback() =>
    defaultTargetPlatform == TargetPlatform.windows
    ? const [emojiFontFamily]
    : const [];

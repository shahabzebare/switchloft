import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// The asset with the repo's NOTICE: Switchloft's license and its
/// third-party components (spec M1-19, R6). It is a copy of the NOTICE at
/// the root of the repo, because Flutter bundles only files below app/; a
/// test fails when the two differ.
const String noticeAsset = 'assets/NOTICE';

/// The bundled fonts' licenses: each family's name, and its OFL asset.
const Map<String, String> fontLicenseAssets = {
  'Inter': 'assets/fonts/Inter/OFL.txt',
  'Noto Sans Arabic': 'assets/fonts/NotoSansArabic/OFL.txt',
  'JetBrains Mono': 'assets/fonts/JetBrainsMono/OFL.txt',
  'Bricolage Grotesque': 'assets/fonts/BricolageGrotesque/OFL.txt',
  'Noto Color Emoji': 'assets/fonts/NotoColorEmoji/OFL.txt',
};

bool _registered = false;

/// Adds NOTICE, as "Switchloft", and each font's OFL to the
/// [LicenseRegistry], which the license page lists (spec M1-19, R6). The
/// files are read when the page opens. Calling it again adds nothing.
///
/// The Dart and Flutter packages' licenses are in the registry already:
/// Flutter's build adds them.
void registerAppLicenses() {
  if (_registered) return;
  _registered = true;
  LicenseRegistry.addLicense(_appLicenses);
}

Stream<LicenseEntry> _appLicenses() async* {
  yield _NoticeEntry(['Switchloft'], await _read(noticeAsset));
  for (final MapEntry(key: font, value: asset) in fontLicenseAssets.entries) {
    yield LicenseEntryWithLineBreaks([font], await _read(asset));
  }
}

/// NOTICE, split into the license page's paragraphs.
///
/// As in [LicenseEntryWithLineBreaks], blank lines end a paragraph, and the
/// lines of a hard-wrapped paragraph join with spaces. But NOTICE also has
/// Markdown: a table, one component to a row, and a heading underlined
/// with `=`. Each table row (a line that starts with `|`) and each
/// underline (a line of only `=` or `-`) is a paragraph of its own, so the
/// table reads one component to a line and the heading stays apart from
/// its underline. NOTICE has no indented text: every paragraph has indent 0.
class _NoticeEntry extends LicenseEntry {
  const _NoticeEntry(this.packages, this.text);

  @override
  final List<String> packages;

  /// NOTICE's text.
  final String text;

  static final RegExp _underline = RegExp(r'^(=+|-+)$');

  @override
  Iterable<LicenseParagraph> get paragraphs {
    final result = <LicenseParagraph>[];
    final prose = <String>[];
    void endProse() {
      if (prose.isEmpty) return;
      result.add(LicenseParagraph(prose.join(' '), 0));
      prose.clear();
    }

    for (final line in const LineSplitter().convert(text)) {
      final trimmed = line.trim();
      if (trimmed.isEmpty) {
        endProse();
      } else if (trimmed.startsWith('|') || _underline.hasMatch(trimmed)) {
        endProse();
        result.add(LicenseParagraph(trimmed, 0));
      } else {
        prose.add(trimmed);
      }
    }
    endProse();
    return result;
  }
}

/// The text of [asset]. Decoded here rather than by `loadString`, which
/// hands texts over 50 KB to another isolate.
Future<String> _read(String asset) async =>
    utf8.decode((await rootBundle.load(asset)).buffer.asUint8List());

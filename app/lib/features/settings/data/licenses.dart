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
  yield LicenseEntryWithLineBreaks(['Switchloft'], await _read(noticeAsset));
  for (final MapEntry(key: font, value: asset) in fontLicenseAssets.entries) {
    yield LicenseEntryWithLineBreaks([font], await _read(asset));
  }
}

/// The text of [asset]. Decoded here rather than by `loadString`, which
/// hands texts over 50 KB to another isolate.
Future<String> _read(String asset) async =>
    utf8.decode((await rootBundle.load(asset)).buffer.asUint8List());

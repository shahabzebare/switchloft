// The license page's entries (spec M1-19, R6, AC3): the repo's NOTICE, from
// an asset, and each bundled font's OFL. Runs from app/ (flutter test's
// working folder).
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/features/settings/data/licenses.dart';

/// The text of [entry], its paragraphs joined by new lines.
String _text(LicenseEntry entry) =>
    entry.paragraphs.map((paragraph) => paragraph.text).join('\n');

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('the NOTICE asset is the repo\'s NOTICE (copy it with '
      '`cp NOTICE app/assets/NOTICE`)', () {
    expect(
      File(noticeAsset).readAsStringSync(),
      File('../NOTICE').readAsStringSync(),
    );
  });

  test('NOTICE and every OFL are bundled assets', () async {
    final manifest = await AssetManifest.loadFromAssetBundle(rootBundle);
    expect(manifest.listAssets(), containsAll([noticeAsset]));
    expect(manifest.listAssets(), containsAll(fontLicenseAssets.values));
  });

  test('every font family in pubspec.yaml has its OFL', () {
    // The folders under assets/fonts/, one per family. Compared as URIs,
    // which use `/` on every system: on Windows, listSync names them
    // `assets/fonts\Inter`, while the asset's parent is `assets/fonts/Inter`.
    final folders = Directory('assets/fonts').listSync().whereType<Directory>();
    expect(
      fontLicenseAssets.values
          .map((asset) => File(asset).parent.uri.path)
          .toSet(),
      folders.map((folder) => folder.uri.path).toSet(),
    );
    for (final asset in fontLicenseAssets.values) {
      expect(
        File(asset).readAsStringSync(),
        contains('SIL OPEN FONT LICENSE'),
        reason: asset,
      );
    }
  });

  test('the registry lists NOTICE as Switchloft, and each font with its '
      'OFL, once (R6)', () async {
    registerAppLicenses();
    registerAppLicenses();
    final entries = await LicenseRegistry.licenses.toList();
    final byPackage = <String, List<LicenseEntry>>{};
    for (final entry in entries) {
      for (final package in entry.packages) {
        byPackage.putIfAbsent(package, () => []).add(entry);
      }
    }

    expect(byPackage['Switchloft'], hasLength(1));
    final notice = _text(byPackage['Switchloft']!.single);
    expect(notice, contains('Copyright 2026 The Switchloft Authors'));
    expect(notice, contains('Third-party components'));
    expect(notice, contains('flutter_rust_bridge'));

    for (final MapEntry(key: font, value: asset) in fontLicenseAssets.entries) {
      expect(byPackage[font], hasLength(1), reason: font);
      expect(
        _text(byPackage[font]!.single),
        contains('SIL OPEN FONT LICENSE'),
        reason: '$font, from $asset',
      );
    }
    expect(byPackage.keys.toSet(), {'Switchloft', ...fontLicenseAssets.keys});
  });
}

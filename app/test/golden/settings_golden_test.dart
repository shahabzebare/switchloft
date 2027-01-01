@Tags(['golden'])
@TestOn('linux')
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/shell/app_shell.dart';
import 'package:switchloft/core/shell/core_status.dart';
import 'package:switchloft/core/window.dart';
import 'package:switchloft/features/settings/ui/settings_screen.dart';
import 'package:switchloft/features/settings/ui/settings_section.dart';

import 'golden_harness.dart';

// The Settings screen (spec M1-19, AC4): Appearance, Privacy (spec M3-19,
// AC6: its two switches as they are when nothing is stored; spec M3-18,
// AC1: "Send read receipts" under them, on), Storage (spec
// M3-13, AC4: a cache of 1.2 GB under its 2 GB limit, with the video switch
// off) and About, at the size they have in a new window (the window less
// the rail and the line about the core), light and dark, English left to
// right and Arabic right to left. Made and compared on Linux only: CI's
// Linux job compares them, and CI's manual run with update_goldens makes
// them.

/// The size of the shell's content in a new window.
final _contentSize = Size(
  kDefaultWindowSize.width - AppRail.width,
  kDefaultWindowSize.height - CoreStatusBar.height,
);

/// The Settings screen open on [section], with the theme and language as
/// the system is, fixed versions, and a media cache of 1.2 GB in 312 files
/// under the default limit of 2 GB, next to a database of 48 MB.
Widget _settings(SettingsSection section) => ProviderScope(
  overrides: [
    coreApiProvider.overrideWithValue(
      FakeCoreApi()
        ..storage = const StorageUsageDto(
          mediaBytes: 1288490189,
          mediaFiles: 312,
          dbBytes: 48 * 1024 * 1024,
          capBytes: 2 * 1024 * 1024 * 1024,
        ),
    ),
    appInfoProvider.overrideWithValue(
      const AppInfo(
        appVersion: '0.1.0',
        coreVersion: '0.1.0',
        schemaVersion: 6,
      ),
    ),
  ],
  child: SettingsScreen(section: section),
);

void main() {
  goldenMatrix(
    'settings_appearance',
    (_) => _settings(SettingsSection.appearance),
    size: _contentSize,
  );

  goldenMatrix(
    'settings_privacy',
    (_) => _settings(SettingsSection.privacy),
    size: _contentSize,
  );

  goldenMatrix(
    'settings_storage',
    (_) => _settings(SettingsSection.storage),
    size: _contentSize,
  );

  goldenMatrix(
    'settings_about',
    (_) => _settings(SettingsSection.about),
    size: _contentSize,
  );
}

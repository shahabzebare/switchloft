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
import 'package:switchloft/features/settings/data/diagnostics_facts.dart';
import 'package:switchloft/features/settings/ui/settings_screen.dart';
import 'package:switchloft/features/settings/ui/settings_section.dart';

import 'golden_harness.dart';

// Settings › About › Diagnostics (spec M5-05, AC6): the names switch, the
// three buttons and the preview of a report with two servers and two
// sessions, at the size the Settings screen has in a new window, light and
// dark, English left to right and Arabic right to left. The report itself
// is English, left to right, in every variant. Save as file is off: this
// build has no file dialog yet. Made and compared on Linux only: CI's Linux
// job compares them, and CI's manual run with update_goldens makes them.

/// The size of the shell's content in a new window.
final _contentSize = Size(
  kDefaultWindowSize.width - AppRail.width,
  kDefaultWindowSize.height - CoreStatusBar.height,
);

const _info = AppInfo(
  appVersion: '0.3.0',
  coreVersion: '0.3.0',
  schemaVersion: 14,
);

const _facts = PlatformFacts(
  flutterVersion: '3.50.1',
  dartVersion: '3.14.0',
  os: 'linux',
  osVersion: 'Linux 6.8.0-45-generic',
  cpuArch: 'x64',
);

/// About's Diagnostics page, on a core with two servers and two sessions.
Widget _diagnostics() => ProviderScope(
  overrides: [
    coreApiProvider.overrideWithValue(
      FakeCoreApi(
        appInfo: _info,
        servers: [
          fakeServer(id: 's1', name: 'Office'),
          fakeServer(
            id: 's2',
            name: 'Home',
            engine: EngineDto.noweb,
            connection: const ConnectionDto.reconnecting(
              attempt: 2,
              reason: DisconnectReasonDto.network(),
            ),
          ),
        ],
        sessions: [
          fakeSession(serverId: 's1', name: 'sales'),
          fakeSession(
            serverId: 's2',
            name: 'default',
            status: const SessionStatusDto.stopped(),
          ),
        ],
      ),
    ),
    appInfoProvider.overrideWithValue(_info),
    platformFactsProvider.overrideWithValue(_facts),
  ],
  child: const SettingsScreen(
    section: SettingsSection.about,
    showDiagnostics: true,
  ),
);

void main() {
  goldenMatrix(
    'settings_diagnostics',
    (_) => _diagnostics(),
    size: _contentSize,
  );
}

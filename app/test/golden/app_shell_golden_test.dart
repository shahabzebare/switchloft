@Tags(['golden'])
@TestOn('linux')
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/window.dart';
import 'package:switchloft/spikes/spike_flags.dart';

import 'golden_harness.dart';

// The shell from #37 (M1-17), opened on the Inbox placeholder with the line
// about the core at its bottom, in a new window's size, on a FakeCoreApi:
// light and dark, English left to right and Arabic right to left (spec
// M1-18, AC5). They replace M1-17's LTR-only goldens. Made and compared on
// Linux only: CI's Linux job compares them, and CI's manual run with
// update_goldens makes them.

/// The routed shell, on [core], without the Spikes entry of debug builds.
Widget _shell(CoreApi core, {BridgeError? startError}) => ProviderScope(
  overrides: [
    coreApiProvider.overrideWithValue(core),
    coreStartErrorProvider.overrideWithValue(startError),
    showSpikesProvider.overrideWithValue(false),
  ],
  child: Consumer(
    builder: (context, ref, _) =>
        Router.withConfig(config: ref.watch(routerProvider)),
  ),
);

void main() {
  goldenMatrix(
    'app_shell_ready',
    (_) => _shell(
      FakeCoreApi(
        servers: [
          fakeServer(),
          fakeServer(id: 'server-2', name: 'Home'),
        ],
      ),
    ),
    size: kDefaultWindowSize,
  );

  goldenMatrix(
    'app_shell_error',
    (_) => _shell(
      FakeCoreApi(),
      startError: const BridgeError(
        code: ErrorCode.store,
        message: 'database is locked',
      ),
    ),
    size: kDefaultWindowSize,
  );
}

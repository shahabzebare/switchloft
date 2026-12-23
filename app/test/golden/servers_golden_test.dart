@Tags(['golden'])
@TestOn('linux')
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/window.dart';
import 'package:switchloft/features/servers/ui/add_server_dialog.dart';
import 'package:switchloft/features/servers/ui/servers_screen.dart';

import 'golden_harness.dart';

// The servers screens of #40 (spec M1-20, AC6), on a FakeCoreApi: the
// add-server dialog with an error and with the http warning, the list with
// two servers in different connection states, and the empty state. Light
// and dark, English left to right and Arabic right to left. Made and
// compared on Linux only: CI's manual run with update_goldens makes them.

/// [child] on [core], as the app has it.
Widget _onCore(CoreApi core, Widget child) => ProviderScope(
  overrides: [
    coreApiProvider.overrideWithValue(core),
    coreStartErrorProvider.overrideWithValue(null),
  ],
  child: child,
);

/// The dialog as it shows over the app, without the route around it.
Widget _dialog(CoreApi core) =>
    _onCore(core, const Center(child: AddServerDialog()));

const _dialogSize = Size(640, 860);

void main() {
  goldenMatrix(
    'servers_add_dialog_error',
    (_) {
      final core = FakeCoreApi();
      core.onAddServer = (input) async {
        core.push([
          UiEvent.probeProgress(
            requestId: input.requestId,
            step: ProbeStepDto.version,
            state: ProbeStateDto.failed,
          ),
        ]);
        throw const BridgeError(code: ErrorCode.wrongKey, message: 'wrong');
      };
      return _dialog(core);
    },
    size: _dialogSize,
    act: (tester) async {
      await tester.enterText(
        find.byKey(const ValueKey('add-server-url')),
        'https://waha.example.com',
      );
      await tester.enterText(
        find.byKey(const ValueKey('add-server-key')),
        'not-the-key',
      );
      await tester.enterText(
        find.byKey(const ValueKey('add-server-name')),
        'Office',
      );
      await tester.tap(find.byKey(const ValueKey('add-server-submit')));
    },
  );

  goldenMatrix(
    'servers_add_dialog_http_warning',
    (_) => _dialog(FakeCoreApi()),
    size: _dialogSize,
    act: (tester) async {
      await tester.enterText(
        find.byKey(const ValueKey('add-server-url')),
        'http://192.168.1.20:3000',
      );
      await tester.enterText(
        find.byKey(const ValueKey('add-server-key')),
        'secret-key',
      );
    },
  );

  goldenMatrix(
    'servers_list',
    (_) => _onCore(
      FakeCoreApi(
        servers: [
          fakeServer(sessionCount: 3),
          const ServerDto(
            id: 'server-2',
            name: 'Lab',
            baseUrl: 'http://192.168.1.20:3000',
            engine: EngineDto.noweb,
            version: '2026.5.2',
            tier: TierDto.plus,
            connection: ConnectionDto.reconnecting(
              attempt: 3,
              reason: DisconnectReasonDto.network(),
            ),
            insecureHttp: true,
            sessionCount: 1,
          ),
        ],
        sessions: [
          const SessionDto(
            serverId: 'server-1',
            name: 'sales',
            status: SessionStatusDto.working(),
            statusData: StatusDataDto.none(),
            unreadChats: 0,
            unreadMessages: 0,
            unreadMentions: 0,
            meId: '15550100001@c.us',
            mePushname: 'Sales desk',
          ),
          const SessionDto(
            serverId: 'server-1',
            name: 'support',
            status: SessionStatusDto.scanQrCode(),
            statusData: StatusDataDto.none(),
            unreadChats: 0,
            unreadMessages: 0,
            unreadMentions: 0,
          ),
          const SessionDto(
            serverId: 'server-1',
            name: 'archive',
            status: SessionStatusDto.stopped(),
            statusData: StatusDataDto.none(),
            unreadChats: 0,
            unreadMessages: 0,
            unreadMentions: 0,
            meId: '15550100002@c.us',
            mePushname: 'Archive',
          ),
        ],
      ),
      const ServersScreen(),
    ),
    size: kDefaultWindowSize,
    act: (tester) =>
        tester.tap(find.byKey(const ValueKey('server-card-server-1'))),
  );

  goldenMatrix(
    'servers_empty',
    (_) => _onCore(FakeCoreApi(), const ServersScreen()),
    size: kDefaultWindowSize,
  );
}

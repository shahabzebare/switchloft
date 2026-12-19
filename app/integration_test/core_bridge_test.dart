// The real Rust core through the real bridge (spec M1-16, AC1): it starts, has
// no servers, and sends a batch. Only here do values go through the real codec.
// Run with: flutter test integration_test/core_bridge_test.dart -d macos
//
// No key is stored or read here: see temporaryConfig. The one server this
// adds fails at its first step, before anything is asked or stored.
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:switchloft/core/bridge/app_folders.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/src/rust/frb_generated.dart';

import 'temporary_config.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  test('in the macOS sandbox, the app keeps its files in its container', () {
    const container = '/Library/Containers/app.switchloft.Switchloft/Data/';
    final config = initConfigOfThisComputer();
    for (final folder in [config.appDataDir, config.cacheDir, config.logsDir]) {
      expect(folder, contains(container));
    }
  }, skip: !Platform.isMacOS);

  // It comes before the test that starts the core: there is one per process.
  test('before init, the stream says that the core is not running', () async {
    if (!RustLib.instance.initialized) await RustLib.init();
    const CoreApi core = RustCoreApi();
    final batches = await core.uiEvents().toList().timeout(
      const Duration(seconds: 10),
    );
    expect(batches, hasLength(1), reason: 'the stream ends after it');
    expect(batches.single.events, [
      isA<UiEvent_Error>().having(
        (event) => event.field0.code,
        'code',
        ErrorCode.notInitialized,
      ),
    ]);
  });

  test('the core starts, lists no servers and sends a batch', () async {
    const CoreApi core = RustCoreApi();
    final config = await temporaryConfig();

    final info = await core.init(config);
    expect(info.schemaVersion, greaterThan(0));
    expect(await core.init(config), info, reason: 'a second init');
    expect(File('${config.appDataDir}/store.db').existsSync(), isTrue);
    expect(Directory(config.logsDir).listSync(), hasLength(1));

    final batch = core.uiEvents().first;
    expect(await core.listServers(), isEmpty);
    expect(await core.listSessions(), isEmpty);

    const notAUrl = AddServerInput(
      requestId: 'req-1',
      baseUrl: 'http://',
      apiKey: 'not-a-real-key',
    );
    await expectLater(
      core.addServer(notAUrl),
      throwsA(
        isA<BridgeError>().having(
          (error) => error.code,
          'code',
          ErrorCode.invalidUrl,
        ),
      ),
    );
    final received = await batch.timeout(const Duration(seconds: 10));
    expect(received.events, [
      const UiEvent.probeProgress(
        requestId: 'req-1',
        step: ProbeStepDto.normalize,
        state: ProbeStateDto.failed,
      ),
    ]);
    expect(await core.listServers(), isEmpty, reason: 'nothing was stored');

    await core.setSetting('appearance.theme', '"dark"');
    expect(await core.getSettings(), const [
      SettingDto(name: 'appearance.theme', valueJson: '"dark"'),
    ]);
    await core.setWindowState(visible: false);
  });
}

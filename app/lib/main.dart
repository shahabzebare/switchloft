import 'dart:io' show Platform;

import 'package:material_ui/material_ui.dart';

import 'app.dart';
import 'core/window.dart';
import 'src/rust/api.dart' as core;
import 'src/rust/frb_generated.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await RustLib.init();
  Stream<core.UiEventBatch> events;
  try {
    // Idempotent: a hot restart gets the same core back (spec P0-05, R4).
    await core.init(
      cfg: core.InitConfig(dataDir: '', locale: Platform.localeName),
    );
    events = core.uiEvents();
  } on core.BridgeError catch (error) {
    // Shown on screen instead of crashing (R6).
    events = Stream<core.UiEventBatch>.error(error);
  }
  initWindow();
  runApp(SwitchloftApp(events: events));
}

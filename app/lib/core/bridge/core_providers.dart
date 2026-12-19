import 'package:riverpod_annotation/riverpod_annotation.dart';

import 'core_api.dart';

part 'core_providers.g.dart';

/// The core that the app talks to. `runSwitchloft` sets the one it started;
/// tests set a `FakeCoreApi`.
@Riverpod(keepAlive: true)
CoreApi coreApi(Ref ref) => const RustCoreApi();

/// Why the core didn't start, or null when it did. `runSwitchloft` sets it.
@Riverpod(keepAlive: true)
BridgeError? coreStartError(Ref ref) => null;

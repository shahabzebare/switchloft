// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'window_focus.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// What the core is told about the window (spec M3-10, R7): whether it
/// shows, by Flutter's [AppLifecycleListener], and which chat's thread
/// shows in it. Each change goes to `set_window_state` once, never on a
/// timer. Window focus is #82's.
///
/// It starts as the core does: a visible window with no chat. The app keeps
/// it alive from its start, so that a hidden window is told also while no
/// thread ever showed.

@ProviderFor(WindowFocus)
final windowFocusProvider = WindowFocusProvider._();

/// What the core is told about the window (spec M3-10, R7): whether it
/// shows, by Flutter's [AppLifecycleListener], and which chat's thread
/// shows in it. Each change goes to `set_window_state` once, never on a
/// timer. Window focus is #82's.
///
/// It starts as the core does: a visible window with no chat. The app keeps
/// it alive from its start, so that a hidden window is told also while no
/// thread ever showed.
final class WindowFocusProvider
    extends $NotifierProvider<WindowFocus, ({ChatRef? chat, bool visible})> {
  /// What the core is told about the window (spec M3-10, R7): whether it
  /// shows, by Flutter's [AppLifecycleListener], and which chat's thread
  /// shows in it. Each change goes to `set_window_state` once, never on a
  /// timer. Window focus is #82's.
  ///
  /// It starts as the core does: a visible window with no chat. The app keeps
  /// it alive from its start, so that a hidden window is told also while no
  /// thread ever showed.
  WindowFocusProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'windowFocusProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$windowFocusHash();

  @$internal
  @override
  WindowFocus create() => WindowFocus();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(({ChatRef? chat, bool visible}) value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<({ChatRef? chat, bool visible})>(
        value,
      ),
    );
  }
}

String _$windowFocusHash() => r'b3407b43813bdc8030f814cbb0f58e482ec04ab3';

/// What the core is told about the window (spec M3-10, R7): whether it
/// shows, by Flutter's [AppLifecycleListener], and which chat's thread
/// shows in it. Each change goes to `set_window_state` once, never on a
/// timer. Window focus is #82's.
///
/// It starts as the core does: a visible window with no chat. The app keeps
/// it alive from its start, so that a hidden window is told also while no
/// thread ever showed.

abstract class _$WindowFocus
    extends $Notifier<({ChatRef? chat, bool visible})> {
  ({ChatRef? chat, bool visible}) build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref =
        this.ref
            as $Ref<
              ({ChatRef? chat, bool visible}),
              ({ChatRef? chat, bool visible})
            >;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<
                ({ChatRef? chat, bool visible}),
                ({ChatRef? chat, bool visible})
              >,
              ({ChatRef? chat, bool visible}),
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}

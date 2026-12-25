// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'inbox_controller.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The inbox's chat list (`inboxControllerProvider`; spec M3-09, R2, R5,
/// R6, R8, R11).
///
/// It holds the loaded pages as [InboxEntry]s and their rows in an LRU, and
/// keeps them up to date from the core's chat events without reading the
/// pages again: a chat that changed is read with `chatRows` and placed by
/// binary search, unless it lands below the loaded pages while more
/// follow: it leaves the list then, and comes with a later page.

@ProviderFor(InboxController)
final inboxControllerProvider = InboxControllerProvider._();

/// The inbox's chat list (`inboxControllerProvider`; spec M3-09, R2, R5,
/// R6, R8, R11).
///
/// It holds the loaded pages as [InboxEntry]s and their rows in an LRU, and
/// keeps them up to date from the core's chat events without reading the
/// pages again: a chat that changed is read with `chatRows` and placed by
/// binary search, unless it lands below the loaded pages while more
/// follow: it leaves the list then, and comes with a later page.
final class InboxControllerProvider
    extends $NotifierProvider<InboxController, InboxState> {
  /// The inbox's chat list (`inboxControllerProvider`; spec M3-09, R2, R5,
  /// R6, R8, R11).
  ///
  /// It holds the loaded pages as [InboxEntry]s and their rows in an LRU, and
  /// keeps them up to date from the core's chat events without reading the
  /// pages again: a chat that changed is read with `chatRows` and placed by
  /// binary search, unless it lands below the loaded pages while more
  /// follow: it leaves the list then, and comes with a later page.
  InboxControllerProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'inboxControllerProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$inboxControllerHash();

  @$internal
  @override
  InboxController create() => InboxController();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(InboxState value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<InboxState>(value),
    );
  }
}

String _$inboxControllerHash() => r'a9c34b6663c1ea0149e9281b06b0833222c89840';

/// The inbox's chat list (`inboxControllerProvider`; spec M3-09, R2, R5,
/// R6, R8, R11).
///
/// It holds the loaded pages as [InboxEntry]s and their rows in an LRU, and
/// keeps them up to date from the core's chat events without reading the
/// pages again: a chat that changed is read with `chatRows` and placed by
/// binary search, unless it lands below the loaded pages while more
/// follow: it leaves the list then, and comes with a later page.

abstract class _$InboxController extends $Notifier<InboxState> {
  InboxState build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<InboxState, InboxState>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<InboxState, InboxState>,
              InboxState,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}

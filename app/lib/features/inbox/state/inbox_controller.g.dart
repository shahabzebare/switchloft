// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'inbox_controller.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The inbox's chat list (`inboxControllerProvider`; spec M3-09, R2, R5,
/// R6, R8, R11).

@ProviderFor(InboxController)
final inboxControllerProvider = InboxControllerProvider._();

/// The inbox's chat list (`inboxControllerProvider`; spec M3-09, R2, R5,
/// R6, R8, R11).
final class InboxControllerProvider
    extends $NotifierProvider<InboxController, InboxState> {
  /// The inbox's chat list (`inboxControllerProvider`; spec M3-09, R2, R5,
  /// R6, R8, R11).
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

String _$inboxControllerHash() => r'fe290e6bad1492e83295489d58a412b4b96a611b';

/// The inbox's chat list (`inboxControllerProvider`; spec M3-09, R2, R5,
/// R6, R8, R11).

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

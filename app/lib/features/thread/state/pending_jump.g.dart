// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'pending_jump.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The jump the next thread of its chat makes when it opens, instead of
/// opening at the newest page: a search hit sets it, then opens the chat
/// (spec M3-21, R5). The thread takes it.

@ProviderFor(PendingJump)
final pendingJumpProvider = PendingJumpProvider._();

/// The jump the next thread of its chat makes when it opens, instead of
/// opening at the newest page: a search hit sets it, then opens the chat
/// (spec M3-21, R5). The thread takes it.
final class PendingJumpProvider
    extends $NotifierProvider<PendingJump, ThreadJump?> {
  /// The jump the next thread of its chat makes when it opens, instead of
  /// opening at the newest page: a search hit sets it, then opens the chat
  /// (spec M3-21, R5). The thread takes it.
  PendingJumpProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'pendingJumpProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$pendingJumpHash();

  @$internal
  @override
  PendingJump create() => PendingJump();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(ThreadJump? value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<ThreadJump?>(value),
    );
  }
}

String _$pendingJumpHash() => r'5cd80f5a30c03d5a870b24c0c2a54b23c6222628';

/// The jump the next thread of its chat makes when it opens, instead of
/// opening at the newest page: a search hit sets it, then opens the chat
/// (spec M3-21, R5). The thread takes it.

abstract class _$PendingJump extends $Notifier<ThreadJump?> {
  ThreadJump? build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<ThreadJump?, ThreadJump?>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<ThreadJump?, ThreadJump?>,
              ThreadJump?,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}

// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'thread_controller.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// A chat's thread.

@ProviderFor(ThreadController)
final threadControllerProvider = ThreadControllerFamily._();

/// A chat's thread.
final class ThreadControllerProvider
    extends $NotifierProvider<ThreadController, ThreadState> {
  /// A chat's thread.
  ThreadControllerProvider._({
    required ThreadControllerFamily super.from,
    required ChatRef super.argument,
  }) : super(
         retry: null,
         name: r'threadControllerProvider',
         isAutoDispose: true,
         dependencies: null,
         $allTransitiveDependencies: null,
       );

  @override
  String debugGetCreateSourceHash() => _$threadControllerHash();

  @override
  String toString() {
    return r'threadControllerProvider'
        ''
        '($argument)';
  }

  @$internal
  @override
  ThreadController create() => ThreadController();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(ThreadState value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<ThreadState>(value),
    );
  }

  @override
  bool operator ==(Object other) {
    return other is ThreadControllerProvider && other.argument == argument;
  }

  @override
  int get hashCode {
    return argument.hashCode;
  }
}

String _$threadControllerHash() => r'2c9701c0ea225d05e81eccbb6e04faa08ed2b8ae';

/// A chat's thread.

final class ThreadControllerFamily extends $Family
    with
        $ClassFamilyOverride<
          ThreadController,
          ThreadState,
          ThreadState,
          ThreadState,
          ChatRef
        > {
  ThreadControllerFamily._()
    : super(
        retry: null,
        name: r'threadControllerProvider',
        dependencies: null,
        $allTransitiveDependencies: null,
        isAutoDispose: true,
      );

  /// A chat's thread.

  ThreadControllerProvider call(ChatRef chat) =>
      ThreadControllerProvider._(argument: chat, from: this);

  @override
  String toString() => r'threadControllerProvider';
}

/// A chat's thread.

abstract class _$ThreadController extends $Notifier<ThreadState> {
  late final _$args = ref.$arg as ChatRef;
  ChatRef get chat => _$args;

  ThreadState build(ChatRef chat);
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<ThreadState, ThreadState>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<ThreadState, ThreadState>,
              ThreadState,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, () => build(_$args));
  }
}

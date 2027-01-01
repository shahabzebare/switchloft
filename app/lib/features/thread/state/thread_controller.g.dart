// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'thread_controller.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The most messages a thread keeps: [kMessageWindowCap]. Tests set a
/// smaller one.

@ProviderFor(threadWindowCap)
final threadWindowCapProvider = ThreadWindowCapProvider._();

/// The most messages a thread keeps: [kMessageWindowCap]. Tests set a
/// smaller one.

final class ThreadWindowCapProvider extends $FunctionalProvider<int, int, int>
    with $Provider<int> {
  /// The most messages a thread keeps: [kMessageWindowCap]. Tests set a
  /// smaller one.
  ThreadWindowCapProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'threadWindowCapProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$threadWindowCapHash();

  @$internal
  @override
  $ProviderElement<int> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  int create(Ref ref) {
    return threadWindowCap(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(int value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<int>(value),
    );
  }
}

String _$threadWindowCapHash() => r'2f581f1ef8096a2d4b7650106f2b68c2439a67a3';

/// A chat's thread (`threadControllerProvider(chat)`; spec M3-10).
///
/// It opens at the newest page, pages older and newer as the view asks
/// (R2), jumps to a date or a message (R4, R5), keeps the window under its
/// cap (R9), and keeps the loaded messages up to date from the core's
/// `MessagesChanged` (R8, R10): it reads the ones it holds with
/// `messageRows`, once per batch of events, at most 200 a call, and places
/// new ones at the bottom while the newest page is loaded (R6). A newer
/// answer about a message wins over an older one.
///
/// What fails is logged by the error's type only: its text can hold a
/// message's.

@ProviderFor(ThreadController)
final threadControllerProvider = ThreadControllerFamily._();

/// A chat's thread (`threadControllerProvider(chat)`; spec M3-10).
///
/// It opens at the newest page, pages older and newer as the view asks
/// (R2), jumps to a date or a message (R4, R5), keeps the window under its
/// cap (R9), and keeps the loaded messages up to date from the core's
/// `MessagesChanged` (R8, R10): it reads the ones it holds with
/// `messageRows`, once per batch of events, at most 200 a call, and places
/// new ones at the bottom while the newest page is loaded (R6). A newer
/// answer about a message wins over an older one.
///
/// What fails is logged by the error's type only: its text can hold a
/// message's.
final class ThreadControllerProvider
    extends $NotifierProvider<ThreadController, ThreadState> {
  /// A chat's thread (`threadControllerProvider(chat)`; spec M3-10).
  ///
  /// It opens at the newest page, pages older and newer as the view asks
  /// (R2), jumps to a date or a message (R4, R5), keeps the window under its
  /// cap (R9), and keeps the loaded messages up to date from the core's
  /// `MessagesChanged` (R8, R10): it reads the ones it holds with
  /// `messageRows`, once per batch of events, at most 200 a call, and places
  /// new ones at the bottom while the newest page is loaded (R6). A newer
  /// answer about a message wins over an older one.
  ///
  /// What fails is logged by the error's type only: its text can hold a
  /// message's.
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

String _$threadControllerHash() => r'fddd95ae4dcbef2c6fa8aa3b50f3d74c79b90f84';

/// A chat's thread (`threadControllerProvider(chat)`; spec M3-10).
///
/// It opens at the newest page, pages older and newer as the view asks
/// (R2), jumps to a date or a message (R4, R5), keeps the window under its
/// cap (R9), and keeps the loaded messages up to date from the core's
/// `MessagesChanged` (R8, R10): it reads the ones it holds with
/// `messageRows`, once per batch of events, at most 200 a call, and places
/// new ones at the bottom while the newest page is loaded (R6). A newer
/// answer about a message wins over an older one.
///
/// What fails is logged by the error's type only: its text can hold a
/// message's.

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

  /// A chat's thread (`threadControllerProvider(chat)`; spec M3-10).
  ///
  /// It opens at the newest page, pages older and newer as the view asks
  /// (R2), jumps to a date or a message (R4, R5), keeps the window under its
  /// cap (R9), and keeps the loaded messages up to date from the core's
  /// `MessagesChanged` (R8, R10): it reads the ones it holds with
  /// `messageRows`, once per batch of events, at most 200 a call, and places
  /// new ones at the bottom while the newest page is loaded (R6). A newer
  /// answer about a message wins over an older one.
  ///
  /// What fails is logged by the error's type only: its text can hold a
  /// message's.

  ThreadControllerProvider call(ChatRef chat) =>
      ThreadControllerProvider._(argument: chat, from: this);

  @override
  String toString() => r'threadControllerProvider';
}

/// A chat's thread (`threadControllerProvider(chat)`; spec M3-10).
///
/// It opens at the newest page, pages older and newer as the view asks
/// (R2), jumps to a date or a message (R4, R5), keeps the window under its
/// cap (R9), and keeps the loaded messages up to date from the core's
/// `MessagesChanged` (R8, R10): it reads the ones it holds with
/// `messageRows`, once per batch of events, at most 200 a call, and places
/// new ones at the bottom while the newest page is loaded (R6). A newer
/// answer about a message wins over an older one.
///
/// What fails is logged by the error's type only: its text can hold a
/// message's.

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

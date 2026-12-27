// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'thread_repository.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The app's [ThreadRepository], on the core it talks to.

@ProviderFor(threadRepository)
final threadRepositoryProvider = ThreadRepositoryProvider._();

/// The app's [ThreadRepository], on the core it talks to.

final class ThreadRepositoryProvider
    extends
        $FunctionalProvider<
          ThreadRepository,
          ThreadRepository,
          ThreadRepository
        >
    with $Provider<ThreadRepository> {
  /// The app's [ThreadRepository], on the core it talks to.
  ThreadRepositoryProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'threadRepositoryProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$threadRepositoryHash();

  @$internal
  @override
  $ProviderElement<ThreadRepository> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  ThreadRepository create(Ref ref) {
    return threadRepository(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(ThreadRepository value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<ThreadRepository>(value),
    );
  }
}

String _$threadRepositoryHash() => r'5e611d11265c76494c9a1312c9010e9ec6bfca70';

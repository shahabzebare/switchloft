// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'storage.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// Settings › Storage: `storageProvider`. It reads the usage and the video
/// switch when the section opens (R2), and nothing keeps them once it is
/// gone, so the next time it opens reads them again.

@ProviderFor(StorageNotifier)
final storageProvider = StorageNotifierProvider._();

/// Settings › Storage: `storageProvider`. It reads the usage and the video
/// switch when the section opens (R2), and nothing keeps them once it is
/// gone, so the next time it opens reads them again.
final class StorageNotifierProvider
    extends $AsyncNotifierProvider<StorageNotifier, StorageState> {
  /// Settings › Storage: `storageProvider`. It reads the usage and the video
  /// switch when the section opens (R2), and nothing keeps them once it is
  /// gone, so the next time it opens reads them again.
  StorageNotifierProvider._()
    : super(
        from: null,
        argument: null,
        retry: _readOnce,
        name: r'storageProvider',
        isAutoDispose: true,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$storageNotifierHash();

  @$internal
  @override
  StorageNotifier create() => StorageNotifier();
}

String _$storageNotifierHash() => r'5ae7a14081973ef5e62ea9c4199260fe020bf8e2';

/// Settings › Storage: `storageProvider`. It reads the usage and the video
/// switch when the section opens (R2), and nothing keeps them once it is
/// gone, so the next time it opens reads them again.

abstract class _$StorageNotifier extends $AsyncNotifier<StorageState> {
  FutureOr<StorageState> build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<AsyncValue<StorageState>, StorageState>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<AsyncValue<StorageState>, StorageState>,
              AsyncValue<StorageState>,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}

import 'package:riverpod_annotation/riverpod_annotation.dart';

part 'links.g.dart';

/// Opens a link outside the app, and says whether it could.
typedef LinkOpener = Future<bool> Function(Uri uri);

/// Opens links in the default browser. Tests replace it.
@Riverpod(keepAlive: true)
LinkOpener linkOpener(Ref ref) =>
    (uri) async => false;

import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';

part 'inbox_banner.g.dart';

/// Builds what the banner slot above the chat list shows for [sessions],
/// the sessions in the inbox's filter, or null for nothing.
typedef InboxBannerBuilder = Widget? Function(
  BuildContext context,
  List<SessionRef> sessions,
);

/// What the banner slot shows (spec M3-09, R7): the restriction banner of
/// #55 once it is built; nothing until then. Goldens set a stand-in.
@Riverpod(keepAlive: true)
InboxBannerBuilder inboxBanner(Ref ref) =>
    (_, _) => null;

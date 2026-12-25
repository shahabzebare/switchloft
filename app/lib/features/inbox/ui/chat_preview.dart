import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';

/// What an inbox row shows of its last message (spec M3-09, R4): an icon for
/// its kind, if it has one, and its text.
typedef ChatPreviewText = ({IconData? icon, String text});

/// The preview of [preview] in a chat that is a [group] or not.
ChatPreviewText chatPreview(
  PreviewDto? preview, {
  required bool group,
  required AppLocalizations l10n,
}) => (icon: null, text: '');

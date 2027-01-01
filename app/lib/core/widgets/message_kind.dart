import 'package:material_ui/material_ui.dart';

import '../bridge/core_api.dart';
import '../l10n/l10n.dart';

// How a kind of message is shown where its media isn't: in the inbox's
// preview (spec M3-09, R4) and in a quote (spec M3-11, R4).

/// The icon of a kind of media, or null for text, system lines and
/// messages this build can't show.
IconData? messageKindIcon(MessageKindDto kind) => switch (kind) {
  MessageKindDto.image => Icons.photo_camera_outlined,
  MessageKindDto.video => Icons.videocam_outlined,
  MessageKindDto.voice => Icons.mic_none,
  MessageKindDto.audio => Icons.headphones_outlined,
  MessageKindDto.document => Icons.insert_drive_file_outlined,
  MessageKindDto.sticker => Icons.emoji_emotions_outlined,
  MessageKindDto.location => Icons.location_on_outlined,
  MessageKindDto.vCard => Icons.person_outline,
  MessageKindDto.poll => Icons.poll_outlined,
  MessageKindDto.text ||
  MessageKindDto.system ||
  MessageKindDto.unknown => null,
};

/// The name of a kind of message, for one without text.
String messageKindName(MessageKindDto kind, AppLocalizations l10n) =>
    switch (kind) {
      MessageKindDto.image => l10n.previewPhoto,
      MessageKindDto.video => l10n.previewVideo,
      MessageKindDto.voice => l10n.previewVoice,
      MessageKindDto.audio => l10n.previewAudio,
      MessageKindDto.document => l10n.previewDocument,
      MessageKindDto.sticker => l10n.previewSticker,
      MessageKindDto.location => l10n.previewLocation,
      MessageKindDto.vCard => l10n.previewContact,
      MessageKindDto.poll => l10n.previewPoll,
      MessageKindDto.system => l10n.previewSystem,
      MessageKindDto.text || MessageKindDto.unknown => l10n.previewUnknown,
    };

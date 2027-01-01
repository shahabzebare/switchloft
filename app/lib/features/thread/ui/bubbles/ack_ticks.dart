import 'package:material_ui/material_ui.dart';

import '../../../../core/bridge/core_api.dart';
import '../../../../core/l10n/l10n.dart';
import '../../../../core/theme/tokens.dart';

/// What an own message's ticks say (spec M3-11, R8).
enum TickState {
  /// Sending failed (ack -1): a red "!".
  failed,

  /// Not on WhatsApp's server yet (ack 0): a clock.
  pending,

  /// On the server (ack 1): one grey tick.
  sent,

  /// On the recipient's device (ack 2): two grey ticks.
  delivered,

  /// Read (ack 3): two blue ticks.
  read,

  /// Played (ack 4): two blue ticks, and a played mark on voice and video.
  played,
}

/// The ticks of [message]: null for a received message, and for an own one
/// whose ack isn't known.
TickState? tickStateOf(MessageDto message) {
  if (!message.fromMe) return null;
  if (message.failed) return TickState.failed;
  return switch (message.ack) {
    AckDto.error => TickState.failed,
    AckDto.pending => TickState.pending,
    AckDto.server => TickState.sent,
    AckDto.device => TickState.delivered,
    AckDto.read => TickState.read,
    AckDto.played => TickState.played,
    null => null,
  };
}

/// What a screen reader says of [state] (R10).
String tickStatus(TickState state, AppLocalizations l10n) => switch (state) {
  TickState.failed => l10n.threadStatusFailed,
  TickState.pending => l10n.threadStatusPending,
  TickState.sent => l10n.threadStatusSent,
  TickState.delivered => l10n.threadStatusDelivered,
  TickState.read => l10n.threadStatusRead,
  TickState.played => l10n.threadStatusPlayed,
};

/// An own message's ticks, in its bubble's colors: grey ticks in the meta
/// color, read ticks in their blue, the failed mark in its red.
class AckTicks extends StatelessWidget {
  /// The ticks of [state] on a message of [kind], in [ink].
  const AckTicks({
    super.key,
    required this.state,
    required this.kind,
    required this.ink,
  });

  /// What the ticks say.
  final TickState state;

  /// What the message is: voice and video get the played mark.
  final MessageKindDto kind;

  /// The colors of the message's bubble.
  final BubbleInk ink;

  static const double _size = 15;

  @override
  Widget build(BuildContext context) {
    final (icon, color) = switch (state) {
      TickState.failed => (Icons.error_outline, ink.tickError),
      TickState.pending => (Icons.schedule, ink.meta),
      TickState.sent => (Icons.done, ink.meta),
      TickState.delivered => (Icons.done_all, ink.meta),
      TickState.read || TickState.played => (Icons.done_all, ink.tickRead),
    };
    final played =
        state == TickState.played &&
        (kind == MessageKindDto.voice || kind == MessageKindDto.video);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(icon, size: _size, color: color),
        if (played)
          Icon(Icons.play_arrow_rounded, size: _size, color: ink.tickRead),
      ],
    );
  }
}

import 'dart:async';
import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';
import 'package:url_launcher/url_launcher.dart';

import '../../core/text/format_spans.dart';
import '../../core/text/text_direction.dart';
import '../../core/text/whatsapp_format.dart';
import '../../core/theme/emoji_font.dart';
import '../../src/rust/api/spike.dart';
import 'selection/thread_selection.dart';

// Spike code (P0-10, #11): message bubbles for the thread spike. #73 turns
// them into production widgets with theme tokens and localized strings.

/// Opens a link outside the app.
typedef LinkLauncher = Future<bool> Function(Uri uri);

/// Opens [uri] in the default browser (R6).
Future<bool> launchLinkExternally(Uri uri) =>
    launchUrl(uri, mode: LaunchMode.externalApplication);

/// Bubble colours from plan §5.5. Theme tokens arrive with M1-17.
abstract final class SpikeColors {
  static Color sent(Brightness b) =>
      b == Brightness.light ? const Color(0xFFD9FDD3) : const Color(0xFF005C4B);
  static Color received(Brightness b) =>
      b == Brightness.light ? const Color(0xFFFFFFFF) : const Color(0xFF202C33);
  static Color background(Brightness b) =>
      b == Brightness.light ? const Color(0xFFEFEAE2) : const Color(0xFF0B141A);
  static Color accent(Brightness b) =>
      b == Brightness.light ? const Color(0xFF008069) : const Color(0xFF00A884);
}

/// The text style of message bodies: Inter, with Noto Sans Arabic for
/// Arabic letters, and the flags font on Windows (P0-13 R4).
TextStyle bubbleTextStyle(BuildContext context) => TextStyle(
  fontFamily: 'Inter',
  fontFamilyFallback: ['NotoSansArabic', ...emojiFontFallback()],
  fontSize: 14.5,
  height: 1.35,
  color: Theme.of(context).colorScheme.onSurface,
);

/// How a WhatsApp ID reads in a bubble: `+<number>` for phone numbers.
String displaySender(String id) {
  final at = id.indexOf('@');
  final user = at < 0 ? id : id.substring(0, at);
  return id.endsWith('@c.us') ? '+$user' : user;
}

TextDirection _directionOf(String text, BuildContext context) =>
    switch (firstStrongDirection(text)) {
      StrongDirection.rtl => TextDirection.rtl,
      StrongDirection.ltr => TextDirection.ltr,
      null => Directionality.of(context),
    };

/// One message: sender, reply preview, media, text and time, aligned to the
/// end for own messages and to the start for others.
class MessageBubble extends StatelessWidget {
  const MessageBubble({
    super.key,
    required this.message,
    required this.maxWidth,
    this.launchLink = launchLinkExternally,
    this.highlight,
    this.onQuoteTap,
  });

  final SpikeMessageDto message;

  /// The widest the bubble's content may be.
  final double maxWidth;

  final LinkLauncher launchLink;

  /// How strongly to highlight the row, from 1 down to 0, for a jump target
  /// (P0-11 R6). Null for other messages.
  final ValueListenable<double>? highlight;

  /// Called with the quoted message's pk when its quote is tapped (P0-11
  /// R5). Quotes of messages that aren't in the chat can't be tapped.
  final ValueChanged<int>? onQuoteTap;

  static const ValueListenable<double> _noHighlight = AlwaysStoppedAnimation(0);

  static const double _padding = 8;
  static const double _timeHeight = 14;

  @override
  Widget build(BuildContext context) {
    final brightness = Theme.of(context).brightness;
    final m = message;
    final content = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      // Only the message text can be selected: the sender, quote, media and
      // time are left out (P0-12 R2).
      children: [
        if (!m.fromMe)
          SelectionContainer.disabled(child: _SenderLabel(sender: m.sender)),
        if (m.reply case final reply?)
          SelectionContainer.disabled(
            child: switch ((reply.pk, onQuoteTap)) {
              (final int pk, final onTap?) => MouseRegion(
                key: ValueKey('quote-${m.pk}'),
                cursor: SystemMouseCursors.click,
                child: GestureDetector(
                  onTap: () => onTap(pk),
                  child: Semantics(
                    button: true,
                    child: ReplyPreview(reply: reply),
                  ),
                ),
              ),
              _ => ReplyPreview(reply: reply),
            },
          ),
        SelectionContainer.disabled(
          child: switch (m.kind) {
            SpikeMessageKind.image => ImageBody(message: m, maxWidth: maxWidth),
            SpikeMessageKind.voice => VoiceBody(message: m, maxWidth: maxWidth),
            SpikeMessageKind.text => const SizedBox.shrink(),
          },
        ),
        if (m.body.isNotEmpty)
          TextBody(
            key: ValueKey('body-${m.pk}'),
            text: m.body,
            launchLink: launchLink,
          ),
      ],
    );
    // The highlight is always in the tree, so the row keeps its elements
    // when one starts or ends.
    return ValueListenableBuilder<double>(
      valueListenable: highlight ?? _noHighlight,
      builder: (context, strength, child) => ColoredBox(
        key: ValueKey('highlight-${m.pk}'),
        color: SpikeColors.accent(brightness)
            .withValues(alpha: 0.3 * strength.clamp(0, 1)),
        child: child,
      ),
      child: _row(context, m, brightness, content),
    );
  }

  Widget _row(
    BuildContext context,
    SpikeMessageDto m,
    Brightness brightness,
    Widget content,
  ) {
    return Padding(
      padding: const EdgeInsetsDirectional.symmetric(
        horizontal: 12,
        vertical: 2,
      ),
      child: Align(
        alignment: m.fromMe
            ? AlignmentDirectional.centerEnd
            : AlignmentDirectional.centerStart,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            minWidth: 64,
            maxWidth: maxWidth + 2 * _padding,
          ),
          child: ThreadSelection.bubble(
            context,
            body: m.body,
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: m.fromMe
                    ? SpikeColors.sent(brightness)
                    : SpikeColors.received(brightness),
                borderRadius: BorderRadius.circular(8),
              ),
              child: Padding(
                padding: const EdgeInsetsDirectional.fromSTEB(
                  _padding,
                  6,
                  _padding,
                  4,
                ),
                // The time sits in its own row at the bottom end. A Stack
                // keeps the bubble as wide as its content, without intrinsic
                // layout.
                child: Stack(
                  children: [
                    Padding(
                      padding: const EdgeInsets.only(bottom: _timeHeight),
                      child: content,
                    ),
                    PositionedDirectional(
                      end: 0,
                      bottom: 0,
                      child: SelectionContainer.disabled(
                        child: _TimeLabel(message: m),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _SenderLabel extends StatelessWidget {
  const _SenderLabel({required this.sender});

  final String sender;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(bottom: 2),
    child: Text(
      displaySender(sender),
      textDirection: TextDirection.ltr, // a number, even in an RTL app
      style: TextStyle(
        fontFamily: 'Inter',
        fontSize: 12.5,
        fontWeight: FontWeight.w600,
        color: SpikeColors.accent(Theme.of(context).brightness),
      ),
    ),
  );
}

/// The time, and ticks on own messages, at the bubble's end (P0-13 R2).
/// The spike has no receipts, so the ticks are always "delivered".
class _TimeLabel extends StatelessWidget {
  const _TimeLabel({required this.message});

  final SpikeMessageDto message;

  @override
  Widget build(BuildContext context) {
    final time = DateTime.fromMillisecondsSinceEpoch(message.ts * 1000);
    String two(int n) => n.toString().padLeft(2, '0');
    final color = Theme.of(context).colorScheme.onSurfaceVariant;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          '${two(time.hour)}:${two(time.minute)}',
          key: ValueKey('time-${message.pk}'),
          style: TextStyle(
            fontFamily: 'Inter',
            fontSize: 11,
            height: 1.2,
            color: color,
          ),
        ),
        if (message.fromMe) ...[
          const SizedBox(width: 3),
          Icon(
            Icons.done_all,
            key: ValueKey('ticks-${message.pk}'),
            size: 14,
            color: color,
          ),
        ],
      ],
    );
  }
}

/// The quoted message above a reply.
class ReplyPreview extends StatelessWidget {
  const ReplyPreview({super.key, required this.reply});

  final SpikeReplyDto reply;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final accent = SpikeColors.accent(theme.brightness);
    final text = reply.body.isNotEmpty
        ? reply.body
        : (reply.hasMedia ? 'Media' : '');
    return Container(
      margin: const EdgeInsets.only(bottom: 4),
      padding: const EdgeInsetsDirectional.fromSTEB(8, 4, 8, 4),
      decoration: BoxDecoration(
        color: theme.colorScheme.onSurface.withValues(alpha: 0.06),
        border: BorderDirectional(start: BorderSide(color: accent, width: 3)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            displaySender(reply.sender),
            textDirection: TextDirection.ltr, // a number, even in RTL
            style: TextStyle(
              fontFamily: 'Inter',
              fontSize: 12.5,
              fontWeight: FontWeight.w600,
              color: accent,
            ),
          ),
          Text(
            text,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            textDirection: _directionOf(text, context),
            style: bubbleTextStyle(
              context,
            ).copyWith(fontSize: 13, color: theme.colorScheme.onSurfaceVariant),
          ),
        ],
      ),
    );
  }
}

/// A tap recognizer for links that counts live instances in debug builds,
/// so tests can check that bubbles dispose them.
class LinkTapRecognizer extends TapGestureRecognizer {
  LinkTapRecognizer() {
    assert(() {
      debugLiveCount++;
      return true;
    }());
  }

  /// Recognizers created and not yet disposed (debug builds only).
  @visibleForTesting
  static int debugLiveCount = 0;

  @override
  void dispose() {
    assert(() {
      debugLiveCount--;
      return true;
    }());
    super.dispose();
  }
}

/// The formatted text of a bubble (R6), in the direction of its first strong
/// letter (R7). Owns the recognizers for its links and disposes them.
class TextBody extends StatefulWidget {
  const TextBody({super.key, required this.text, required this.launchLink});

  final String text;
  final LinkLauncher launchLink;

  @override
  State<TextBody> createState() => _TextBodyState();
}

class _TextBodyState extends State<TextBody> {
  final List<LinkTapRecognizer> _recognizers = [];
  TextSpan? _span;
  FormatStyles? _styles;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _styles = _formatStyles(Theme.of(context));
    _span = null;
  }

  @override
  void didUpdateWidget(TextBody oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.text != widget.text ||
        oldWidget.launchLink != widget.launchLink) {
      _span = null;
    }
  }

  TextSpan _buildSpan() {
    // The current RichText still holds the old recognizers until this frame
    // is laid out, so dispose them after the frame.
    final old = List.of(_recognizers);
    _recognizers.clear();
    if (old.isNotEmpty) {
      SchedulerBinding.instance.addPostFrameCallback((_) {
        for (final recognizer in old) {
          recognizer.dispose();
        }
      });
    }
    return buildFormattedSpan(
      parseWhatsApp(widget.text),
      _styles!,
      linkRecognizer: (url) {
        final recognizer = LinkTapRecognizer()..onTap = () => _open(url);
        _recognizers.add(recognizer);
        return recognizer;
      },
    );
  }

  void _open(String url) {
    final uri = Uri.tryParse(url);
    if (uri == null || (uri.scheme != 'https' && uri.scheme != 'http')) return;
    unawaited(widget.launchLink(uri));
  }

  @override
  void dispose() {
    for (final recognizer in _recognizers) {
      recognizer.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Text.rich(
      _span ??= _buildSpan(),
      textDirection: _directionOf(widget.text, context),
      style: bubbleTextStyle(context),
    );
  }

  static FormatStyles _formatStyles(ThemeData theme) {
    final colors = theme.colorScheme;
    return FormatStyles(
      bold: const TextStyle(fontWeight: FontWeight.w700),
      italic: const TextStyle(fontStyle: FontStyle.italic),
      strike: const TextStyle(decoration: TextDecoration.lineThrough),
      code: TextStyle(
        fontFamily: 'JetBrainsMono',
        fontSize: 13,
        backgroundColor: colors.onSurface.withValues(alpha: 0.08),
      ),
      codeBlock: const TextStyle(fontFamily: 'JetBrainsMono', fontSize: 13),
      quote: TextStyle(color: colors.onSurfaceVariant),
      link: TextStyle(
        color: theme.brightness == Brightness.light
            ? const Color(0xFF027EB5)
            : const Color(0xFF53BDEB),
        decoration: TextDecoration.underline,
      ),
      mention: TextStyle(
        color: SpikeColors.accent(theme.brightness),
        fontWeight: FontWeight.w600,
      ),
    );
  }
}

/// An image, sized from the DTO before it decodes (R8).
class ImageBody extends StatelessWidget {
  const ImageBody({super.key, required this.message, required this.maxWidth});

  final SpikeMessageDto message;
  final double maxWidth;

  static const double _maxImageWidth = 300;
  static const double _maxImageHeight = 360;
  static const double _minImageWidth = 160;

  /// The size an image of [width] × [height] pixels gets in the bubble.
  static Size sizeFor(int? width, int? height, double maxWidth) {
    final w = math.min(maxWidth, _maxImageWidth);
    if (width == null || height == null || width <= 0 || height <= 0) {
      return Size(w, w * 3 / 4);
    }
    final h = w * height / width;
    if (h <= _maxImageHeight) return Size(w, h);
    final capped = math.max(_minImageWidth, _maxImageHeight * width / height);
    return Size(math.min(w, capped), _maxImageHeight);
  }

  @override
  Widget build(BuildContext context) {
    final size = sizeFor(message.width, message.height, maxWidth);
    final placeholder = ColoredBox(
      color: Theme.of(context).colorScheme.onSurface.withValues(alpha: 0.08),
      child: const Center(child: Icon(Icons.image_outlined)),
    );
    final path = message.mediaPath;
    return Padding(
      padding: const EdgeInsets.only(bottom: 4),
      child: ClipRRect(
        borderRadius: BorderRadius.circular(6),
        child: SizedBox.fromSize(
          key: ValueKey('image-${message.pk}'),
          size: size,
          child: path == null
              ? placeholder
              : Image.file(
                  File(path),
                  cacheWidth:
                      (size.width * MediaQuery.devicePixelRatioOf(context))
                          .round(),
                  fit: BoxFit.cover,
                  gaplessPlayback: true,
                  errorBuilder: (_, _, _) => placeholder,
                ),
        ),
      ),
    );
  }
}

/// A voice note placeholder: play icon, static waveform and length. No
/// playback (R9; playback is #16).
class VoiceBody extends StatelessWidget {
  const VoiceBody({super.key, required this.message, required this.maxWidth});

  final SpikeMessageDto message;
  final double maxWidth;

  /// `m:ss`, or `-:--` without a length.
  static String formatDuration(int? ms) {
    if (ms == null) return '-:--';
    final seconds = (ms / 1000).round();
    return '${seconds ~/ 60}:${(seconds % 60).toString().padLeft(2, '0')}';
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final accent = SpikeColors.accent(theme.brightness);
    return SizedBox(
      key: ValueKey('voice-${message.pk}'),
      height: 48,
      width: math.min(240, maxWidth),
      child: Row(
        children: [
          Icon(Icons.play_arrow_rounded, size: 32, color: accent),
          const SizedBox(width: 4),
          Expanded(
            child: CustomPaint(
              key: ValueKey('waveform-${message.pk}'),
              size: const Size(double.infinity, 28),
              painter: _WaveformPainter(
                seed: message.pk,
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ),
          const SizedBox(width: 8),
          Text(
            formatDuration(message.durationMs),
            style: TextStyle(
              fontFamily: 'Inter',
              fontSize: 12,
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
        ],
      ),
    );
  }
}

/// Bars of made-up heights, the same for the same [seed].
class _WaveformPainter extends CustomPainter {
  _WaveformPainter({required this.seed, required this.color});

  final int seed;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final random = math.Random(seed);
    final paint = Paint()
      ..color = color
      ..strokeWidth = 2
      ..strokeCap = StrokeCap.round;
    for (var x = 1.0; x < size.width; x += 4) {
      final h = size.height * (0.2 + 0.8 * random.nextDouble());
      final top = (size.height - h) / 2;
      canvas.drawLine(Offset(x, top), Offset(x, top + h), paint);
    }
  }

  @override
  bool shouldRepaint(_WaveformPainter oldDelegate) =>
      oldDelegate.seed != seed || oldDelegate.color != color;
}

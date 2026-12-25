import 'dart:async';
import 'dart:math';

import 'package:material_ui/material_ui.dart';

import '../format.dart';
import 'desktop_player.dart';

/// The current song from beginning to end, as loud as it is. A click or a drag goes to that place.
/// A plain line until the song has been read.
class WaveformBar extends StatefulWidget {
  const WaveformBar({super.key, required this.player, this.height = 56});

  final DesktopPlayer player;
  final double height;

  @override
  State<WaveformBar> createState() => _WaveformBarState();
}

class _WaveformBarState extends State<WaveformBar> {
  static const _bars = 96;

  late final _position = ValueNotifier(widget.player.position);
  Timer? _timer;
  int? _item;
  List<double>? _levels;
  double? _dragged;

  DesktopPlayer get player => widget.player;

  @override
  void initState() {
    super.initState();
    player.addListener(_onPlayer);
    _onPlayer();
  }

  @override
  void dispose() {
    player.removeListener(_onPlayer);
    _timer?.cancel();
    _position.dispose();
    super.dispose();
  }

  void _onPlayer() {
    _position.value = player.position;
    if (player.playing) {
      // The window that is hidden draws nothing, so this costs next to nothing there.
      _timer ??= Timer.periodic(
        const Duration(milliseconds: 250),
        (_) => _position.value = player.position,
      );
    } else {
      _timer?.cancel();
      _timer = null;
    }
    if (player.queueItem != _item) unawaited(_load());
  }

  Future<void> _load() async {
    final item = _item = player.queueItem;
    setState(() => _levels = null);
    if (item == null) return;
    // Not for songs that are only skipped over.
    await Future<void>.delayed(const Duration(milliseconds: 600));
    if (!mounted || item != _item) return;
    List<double>? levels;
    try {
      levels = await player.waveform(item, _bars);
    } on Object {
      // The line is good enough.
    }
    if (mounted && item == _item) setState(() => _levels = levels);
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return LayoutBuilder(
      builder: (context, constraints) {
        final width = constraints.maxWidth;
        void drag(double x) => setState(() => _dragged = (x / width).clamp(0, 1));
        void drop() {
          final to = _dragged;
          setState(() => _dragged = null);
          if (to != null) player.seek(player.duration * to);
        }

        return ValueListenableBuilder(
          valueListenable: _position,
          builder: (context, position, _) {
            final total = player.duration;
            final share = total == Duration.zero
                ? 0.0
                : (position.inMilliseconds / total.inMilliseconds).clamp(0.0, 1.0);
            final style = Theme.of(context).textTheme.bodySmall!
                .copyWith(color: colors.onSurfaceVariant);
            return Column(
              mainAxisSize: MainAxisSize.min,
              spacing: 6,
              children: [
                GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTapDown: (details) => drag(details.localPosition.dx),
                  onTapUp: (_) => drop(),
                  onTapCancel: () => setState(() => _dragged = null),
                  onHorizontalDragUpdate: (details) => drag(details.localPosition.dx),
                  onHorizontalDragEnd: (_) => drop(),
                  child: MouseRegion(
                    cursor: SystemMouseCursors.click,
                    child: CustomPaint(
                      size: Size(width, widget.height),
                      painter: _Painter(
                        levels: _levels,
                        bars: _bars,
                        share: _dragged ?? share,
                        played: colors.primary,
                        ahead: Color.lerp(colors.primary, colors.surface, 0.55)!,
                      ),
                    ),
                  ),
                ),
                Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    Text(formatDuration(position), style: style),
                    Text(formatDuration(total), style: style),
                  ],
                ),
              ],
            );
          },
        );
      },
    );
  }
}

class _Painter extends CustomPainter {
  _Painter({
    required this.levels,
    required this.bars,
    required this.share,
    required this.played,
    required this.ahead,
  });

  final List<double>? levels;
  final int bars;

  /// How much of the song is behind the current position.
  final double share;
  final Color played;
  final Color ahead;

  @override
  void paint(Canvas canvas, Size size) {
    final step = size.width / bars;
    final thick = min(4.0, step * 0.55);
    final paint = Paint();
    for (var bar = 0; bar < bars; bar++) {
      final level = levels?.elementAtOrNull(bar) ?? 0;
      // Quiet parts stay visible, as dots.
      final height = max(thick, level * size.height);
      paint.color = (bar + 0.5) / bars <= share ? played : ahead;
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromCenter(
            center: Offset((bar + 0.5) * step, size.height / 2),
            width: thick,
            height: height,
          ),
          Radius.circular(thick / 2),
        ),
        paint,
      );
    }
    final x = share * size.width;
    canvas.drawLine(
      Offset(x, 0),
      Offset(x, size.height),
      paint
        ..color = played
        ..strokeWidth = 2,
    );
  }

  @override
  bool shouldRepaint(_Painter old) =>
      old.levels != levels ||
      (old.share - share).abs() > 0.0005 ||
      old.played != played ||
      old.ahead != ahead;
}

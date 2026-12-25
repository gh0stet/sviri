import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'format.dart';
import 'player.dart';

/// Position, slider and length of the current track.
class SeekBar extends StatefulWidget {
  const SeekBar({super.key, required this.player, this.padding = 16});

  final Player player;

  /// On both sides.
  final double padding;

  @override
  State<SeekBar> createState() => _SeekBarState();
}

class _SeekBarState extends State<SeekBar> {
  late final _shown = ValueNotifier(widget.player.position);
  late final AppLifecycleListener _lifecycle;
  Timer? _timer;
  double? _dragged;

  @override
  void initState() {
    super.initState();
    widget.player.addListener(_update);
    _lifecycle = AppLifecycleListener(onStateChange: (_) => _update());
    _update();
  }

  @override
  void dispose() {
    widget.player.removeListener(_update);
    _lifecycle.dispose();
    _timer?.cancel();
    _shown.dispose();
    super.dispose();
  }

  /// A few updates per second while something plays and the app is visible. A ticker would redraw
  /// on every refresh of the screen, for as long as music plays.
  void _update() {
    _shown.value = widget.player.position;
    final state = WidgetsBinding.instance.lifecycleState;
    final visible = state == null || state == .resumed || state == .inactive;
    if (visible && widget.player.playing) {
      _timer ??= Timer.periodic(const Duration(milliseconds: 250), (_) {
        _shown.value = widget.player.position;
      });
    } else {
      _timer?.cancel();
      _timer = null;
    }
  }

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: _shown,
    builder: (context, position, _) {
      final total = widget.player.duration.inMilliseconds;
      final value = _dragged ?? (total == 0 ? 0.0 : position.inMilliseconds / total);
      final style = Theme.of(context).textTheme.labelSmall;
      return Padding(
        padding: EdgeInsets.symmetric(horizontal: widget.padding),
        child: Row(
          children: [
            Text(formatDuration(position), style: style),
            Expanded(
              child: Slider(
                value: value.clamp(0, 1),
                onChanged: total == 0 || !widget.player.hasTrack
                    ? null
                    : (v) => setState(() => _dragged = v),
                onChangeEnd: (v) {
                  _dragged = null;
                  widget.player.seek(Duration(milliseconds: (v * total).round()));
                },
              ),
            ),
            Text(formatDuration(widget.player.duration), style: style),
          ],
        ),
      );
    },
  );
}

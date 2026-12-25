import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../format.dart';
import '../player.dart';
import '../theme.dart';
import 'phone_theme.dart';

/// Rebuilds a few times per second while something plays and the app is visible. A ticker would
/// redraw on every refresh of the screen, for as long as music plays.
class PositionBuilder extends StatefulWidget {
  const PositionBuilder({super.key, required this.player, required this.builder});

  final Player player;

  /// Gets the part of the song that has played, 0 to 1.
  final Widget Function(BuildContext context, double played) builder;

  @override
  State<PositionBuilder> createState() => _PositionBuilderState();
}

class _PositionBuilderState extends State<PositionBuilder> {
  late final AppLifecycleListener _lifecycle;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    widget.player.addListener(_update);
    _lifecycle = AppLifecycleListener(onStateChange: (_) => _update());
    _follow();
  }

  @override
  void dispose() {
    widget.player.removeListener(_update);
    _lifecycle.dispose();
    _timer?.cancel();
    super.dispose();
  }

  void _update() {
    setState(() {});
    _follow();
  }

  void _follow() {
    final state = WidgetsBinding.instance.lifecycleState;
    final visible = state == null || state == .resumed || state == .inactive;
    if (visible && widget.player.playing) {
      _timer ??= Timer.periodic(const Duration(milliseconds: 250), (_) => setState(() {}));
    } else {
      _timer?.cancel();
      _timer = null;
    }
  }

  @override
  Widget build(BuildContext context) {
    final total = widget.player.duration.inMilliseconds;
    final played = total == 0 ? 0.0 : widget.player.position.inMilliseconds / total;
    return widget.builder(context, played.clamp(0, 1));
  }
}

/// A thin line that shows how far the song is, on burgundy.
class ProgressLine extends StatelessWidget {
  const ProgressLine({super.key, required this.player});

  final Player player;

  @override
  Widget build(BuildContext context) => ExcludeSemantics(
    child: PositionBuilder(
      player: player,
      builder: (_, played) => LinearProgressIndicator(
        value: played,
        minHeight: 3,
        color: SviriColors.peach,
        backgroundColor: Colors.transparent,
        // The end of the line needs no mark.
        stopIndicatorRadius: 0,
      ),
    ),
  );
}

/// The position in the current song, to drag, with its times below.
class PhoneSeekBar extends StatefulWidget {
  const PhoneSeekBar({super.key, required this.player});

  final Player player;

  @override
  State<PhoneSeekBar> createState() => _PhoneSeekBarState();
}

class _PhoneSeekBarState extends State<PhoneSeekBar> {
  double? _dragged;

  @override
  Widget build(BuildContext context) => PositionBuilder(
    player: widget.player,
    builder: (context, played) {
      final player = widget.player;
      final total = player.duration;
      final value = _dragged ?? played;
      const style = TextStyle(
        fontSize: 14,
        color: onBurgundyMuted,
        fontFeatures: [FontFeature.tabularFigures()],
      );
      return Column(
        children: [
          SizedBox(
            height: 48,
            child: SliderTheme(
              data: SliderTheme.of(context).copyWith(
                trackHeight: 6,
                activeTrackColor: SviriColors.peach,
                inactiveTrackColor: unplayed,
                thumbColor: onBurgundy,
                // As wide as the cover above it.
                trackShape: const _FullWidthTrack(),
              ),
              child: Slider(
                semanticFormatterCallback: (value) => formatDuration(total * value),
                value: value,
                onChanged: total == Duration.zero
                    ? null
                    : (value) => setState(() => _dragged = value),
                onChangeEnd: (value) {
                  _dragged = null;
                  player.seek(total * value);
                },
              ),
            ),
          ),
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Text(formatDuration(total * value), style: style),
              Text(formatDuration(total), style: style),
            ],
          ),
        ],
      );
    },
  );
}

class _FullWidthTrack extends RoundedRectSliderTrackShape {
  const _FullWidthTrack();

  @override
  Rect getPreferredRect({
    required RenderBox parentBox,
    Offset offset = Offset.zero,
    required SliderThemeData sliderTheme,
    bool isEnabled = false,
    bool isDiscrete = false,
  }) {
    final height = sliderTheme.trackHeight!;
    return Rect.fromLTWH(
      offset.dx,
      offset.dy + (parentBox.size.height - height) / 2,
      parentBox.size.width,
      height,
    );
  }
}

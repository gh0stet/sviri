import 'package:material_ui/material_ui.dart';

import '../rust/api/player.dart' show PlayerRepeat;
import '../theme.dart';
import 'desktop_player.dart';

/// Shuffle, previous, play, next and repeat.
class Transport extends StatelessWidget {
  const Transport({super.key, required this.player, this.large = false});

  final DesktopPlayer player;
  final bool large;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      final colors = Theme.of(context).colorScheme;
      final (play, step) = large ? (68.0, 48.0) : (46.0, 36.0);
      Widget round(
        String tooltip,
        IconData icon,
        VoidCallback onPressed, {
        required double size,
        required Color color,
        required Color iconColor,
      }) => IconButton(
        tooltip: tooltip,
        onPressed: player.hasTrack ? onPressed : null,
        icon: Icon(icon),
        iconSize: size * 0.56,
        style: IconButton.styleFrom(
          padding: EdgeInsets.zero,
          fixedSize: Size.square(size),
          minimumSize: Size.zero,
          tapTargetSize: MaterialTapTargetSize.shrinkWrap,
          backgroundColor: color,
          foregroundColor: iconColor,
          disabledBackgroundColor: colors.surfaceContainerHighest,
        ),
      );
      Widget mode(String tooltip, IconData icon, VoidCallback onPressed, {required bool on}) =>
          IconButton(
            tooltip: tooltip,
            iconSize: large ? 24 : 20,
            isSelected: on,
            onPressed: onPressed,
            icon: Icon(icon),
            color: on ? colors.primary : colors.onSurfaceVariant,
          );
      final stepColor = SviriColors.of(context).step;
      return Row(
        mainAxisSize: MainAxisSize.min,
        spacing: large ? 18 : 14,
        children: [
          mode(
            player.shuffle ? 'Shuffle is on' : 'Shuffle is off',
            player.shuffle ? Icons.shuffle_on_outlined : Icons.shuffle,
            player.toggleShuffle,
            on: player.shuffle,
          ),
          round(
            'Previous',
            Icons.skip_previous,
            player.previous,
            size: step,
            color: stepColor,
            iconColor: Colors.white,
          ),
          round(
            player.playing ? 'Pause' : 'Play',
            player.playing ? Icons.pause : Icons.play_arrow,
            player.toggle,
            size: play,
            color: SviriColors.peach,
            iconColor: SviriColors.deep,
          ),
          round(
            'Next',
            Icons.skip_next,
            player.next,
            size: step,
            color: stepColor,
            iconColor: Colors.white,
          ),
          mode(
            switch (player.repeat) {
              PlayerRepeat.off => 'Repeat is off',
              PlayerRepeat.all => 'Repeats the whole list',
              PlayerRepeat.one => 'Repeats this song',
            },
            switch (player.repeat) {
              PlayerRepeat.off => Icons.repeat,
              PlayerRepeat.all => Icons.repeat_on_outlined,
              PlayerRepeat.one => Icons.repeat_one_on_outlined,
            },
            player.cycleRepeat,
            on: player.repeat != PlayerRepeat.off,
          ),
        ],
      );
    },
  );
}

/// The button that mutes, and the slider.
class VolumeControl extends StatelessWidget {
  const VolumeControl({super.key, required this.player, this.width = 120});

  final DesktopPlayer player;
  final double width;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        IconButton(
          tooltip: player.muted ? 'Unmute' : 'Mute',
          iconSize: 20,
          onPressed: () => player.setMuted(!player.muted),
          icon: Icon(player.muted || player.volume == 0 ? Icons.volume_off : Icons.volume_up),
        ),
        Flexible(
          child: SizedBox(
            width: width,
            height: 32,
            child: Slider(
              semanticFormatterCallback: (value) => 'Volume ${value.round()}%',
              max: 100,
              value: player.muted ? 0 : player.volume,
              onChanged: player.setVolume,
            ),
          ),
        ),
      ],
    ),
  );
}

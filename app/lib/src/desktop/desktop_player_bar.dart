import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../rust/api/player.dart' show PlayerRepeat;
import '../seek_bar.dart';
import '../star_rating.dart';
import 'desktop_player.dart';

/// What is open to the right of the list.
enum SidePanel { queue, lyrics }

class DesktopPlayerBar extends StatelessWidget {
  const DesktopPlayerBar({
    super.key,
    required this.player,
    required this.onShowTrack,
    required this.panel,
    required this.onTogglePanel,
    required this.onRate,
  });

  final DesktopPlayer player;

  /// Scrolls the list to the current track.
  final VoidCallback onShowTrack;
  final SidePanel? panel;
  final ValueChanged<SidePanel> onTogglePanel;

  /// Rates the current track.
  final ValueChanged<int> onRate;

  @override
  Widget build(BuildContext context) => Material(
    color: Theme.of(context).colorScheme.surfaceContainer,
    child: Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
      child: ListenableBuilder(
        listenable: player,
        // Sliders are as high as they are allowed to be, which would be the whole window.
        builder: (context, _) => IntrinsicHeight(
          child: Row(
            children: [
              Expanded(flex: 3, child: _track(context)),
              Expanded(flex: 4, child: _transport(context)),
              Expanded(flex: 3, child: _volume(context)),
            ],
          ),
        ),
      ),
    ),
  );

  Widget _track(BuildContext context) {
    final theme = Theme.of(context);
    final error = player.error;
    return Row(
      children: [
        Cover(path: player.cover, size: 56),
        const SizedBox(width: 12),
        Expanded(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (player.title case final title?)
                Tooltip(
                  message: player.track == null ? 'Not in the library' : 'Show in the list',
                  child: InkWell(
                    canRequestFocus: false,
                    onTap: player.track == null ? null : onShowTrack,
                    child: Text(
                      title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.titleSmall,
                    ),
                  ),
                ),
              if (error != null)
                Tooltip(
                  message: error,
                  child: Text(
                    error,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.bodySmall!.copyWith(color: theme.colorScheme.error),
                  ),
                )
              else
                Text(
                  player.artist ?? '',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.textTheme.bodySmall,
                ),
              if (player.track case final track?)
                StarRating(stars: track.rating, size: 16, onRate: onRate),
            ],
          ),
        ),
      ],
    );
  }

  Widget _transport(BuildContext context) {
    final active = Theme.of(context).colorScheme.primary;
    final repeats = player.repeat != PlayerRepeat.off;
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        Row(
          mainAxisAlignment: MainAxisAlignment.center,
          spacing: 4,
          children: [
            IconButton(
              tooltip: player.shuffle ? 'Shuffle is on' : 'Shuffle is off',
              iconSize: 20,
              color: player.shuffle ? active : null,
              onPressed: player.toggleShuffle,
              icon: const Icon(Icons.shuffle),
            ),
            IconButton(
              tooltip: 'Previous',
              onPressed: player.hasTrack ? player.previous : null,
              icon: const Icon(Icons.skip_previous),
            ),
            IconButton.filled(
              tooltip: player.playing ? 'Pause' : 'Play',
              onPressed: player.hasTrack ? player.toggle : null,
              icon: Icon(player.playing ? Icons.pause : Icons.play_arrow),
            ),
            IconButton(
              tooltip: 'Next',
              onPressed: player.hasTrack ? player.next : null,
              icon: const Icon(Icons.skip_next),
            ),
            IconButton(
              tooltip: switch (player.repeat) {
                PlayerRepeat.off => 'Repeat is off',
                PlayerRepeat.all => 'Repeats the whole list',
                PlayerRepeat.one => 'Repeats this song',
              },
              iconSize: 20,
              color: repeats ? active : null,
              onPressed: player.cycleRepeat,
              icon: Icon(player.repeat == PlayerRepeat.one ? Icons.repeat_one : Icons.repeat),
            ),
          ],
        ),
        SeekBar(player: player),
      ],
    );
  }

  Widget _volume(BuildContext context) {
    final silent = player.muted || player.volume == 0;
    return Row(
      mainAxisAlignment: MainAxisAlignment.end,
      children: [
        IconButton(
          tooltip: player.muted ? 'Unmute' : 'Mute',
          iconSize: 20,
          onPressed: () => player.setMuted(!player.muted),
          icon: Icon(silent ? Icons.volume_off : Icons.volume_up),
        ),
        ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 140),
          child: Slider(
            semanticFormatterCallback: (value) => 'Volume ${value.round()}%',
            max: 100,
            value: player.muted ? 0 : player.volume,
            onChanged: player.setVolume,
          ),
        ),
        _panelButton(context, SidePanel.lyrics, 'lyrics', Icons.lyrics_outlined),
        _panelButton(context, SidePanel.queue, 'queue', Icons.queue_music),
      ],
    );
  }

  Widget _panelButton(BuildContext context, SidePanel which, String name, IconData icon) {
    final shown = panel == which;
    return IconButton(
      tooltip: shown ? 'Hide the $name' : 'Show the $name',
      iconSize: 20,
      color: shown ? Theme.of(context).colorScheme.primary : null,
      onPressed: () => onTogglePanel(which),
      icon: Icon(icon),
    );
  }
}

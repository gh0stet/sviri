import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../seek_bar.dart';
import '../star_rating.dart';
import 'desktop_player.dart';
import 'side_panel.dart';
import 'transport.dart';

/// The current song and everything that controls it, below the whole window.
class DesktopPlayerBar extends StatelessWidget {
  const DesktopPlayerBar({
    super.key,
    required this.player,
    required this.onShowTrack,
    required this.panel,
    required this.onTogglePanel,
    required this.onFullScreen,
    required this.onRate,
  });

  final DesktopPlayer player;

  /// Scrolls the list to the current track.
  final VoidCallback onShowTrack;

  /// What is open on the right.
  final SidePanelTab? panel;
  final ValueChanged<SidePanelTab> onTogglePanel;
  final VoidCallback onFullScreen;

  /// Rates the current track.
  final ValueChanged<int> onRate;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return Material(
      color: colors.surfaceContainer,
      shape: Border(top: BorderSide(color: colors.outlineVariant)),
      child: SizedBox(
        height: 92,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 20),
          child: ListenableBuilder(
            listenable: player,
            builder: (context, _) => Row(
              children: [
                Expanded(flex: 3, child: _track(context)),
                const SizedBox(width: 12),
                Expanded(
                  flex: 5,
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    spacing: 4,
                    children: [
                      Transport(player: player),
                      SizedBox(height: 24, child: SeekBar(player: player, padding: 0)),
                    ],
                  ),
                ),
                const SizedBox(width: 12),
                Expanded(flex: 3, child: _right(context)),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _track(BuildContext context) {
    final theme = Theme.of(context);
    final error = player.error;
    if (!player.hasTrack && error == null) return const SizedBox.shrink();
    return Row(
      children: [
        Tooltip(
          message: 'Full screen',
          child: InkWell(
            canRequestFocus: false,
            onTap: onFullScreen,
            child: Cover(path: player.cover, size: 52),
          ),
        ),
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
                      style: theme.textTheme.titleSmall!.copyWith(fontWeight: FontWeight.w600),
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
              else if (player.artistOrFolder case final artist when artist.isNotEmpty)
                Text(
                  artist,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.textTheme.bodySmall!.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
              if (player.trackId != null)
                Padding(
                  padding: const EdgeInsets.only(top: 2),
                  child: StarRating(stars: player.track!.rating, size: 15, onRate: onRate),
                ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _right(BuildContext context) => Row(
    mainAxisAlignment: MainAxisAlignment.end,
    children: [
      _panelButton(context, SidePanelTab.lyrics, 'lyrics', Icons.lyrics_outlined),
      _panelButton(context, SidePanelTab.queue, 'queue', Icons.queue_music),
      Flexible(child: VolumeControl(player: player)),
      IconButton(
        tooltip: 'Full screen (F11)',
        iconSize: 22,
        onPressed: onFullScreen,
        icon: const Icon(Icons.fullscreen),
      ),
    ],
  );

  Widget _panelButton(BuildContext context, SidePanelTab which, String name, IconData icon) {
    final colors = Theme.of(context).colorScheme;
    final shown = panel == which;
    return IconButton(
      tooltip: shown ? 'Hide the $name' : 'Show the $name',
      iconSize: 20,
      style: IconButton.styleFrom(
        backgroundColor: shown ? colors.surfaceContainerHighest : null,
        foregroundColor: shown ? colors.primary : colors.onSurfaceVariant,
      ),
      onPressed: () => onTogglePanel(which),
      icon: Icon(icon),
    );
  }
}

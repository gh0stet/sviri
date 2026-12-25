import 'package:material_ui/material_ui.dart';

import '../library_model.dart';
import '../lyrics_view.dart';
import 'desktop_player.dart';

/// The lyrics of the current track, with a way to edit them.
class LyricsPanel extends StatelessWidget {
  const LyricsPanel({super.key, required this.model, required this.player, required this.onEdit});

  final LibraryModel model;
  final DesktopPlayer player;

  /// Opens the tag editor for the lyrics of a track.
  final ValueChanged<int> onEdit;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Material(
      color: theme.colorScheme.surfaceContainerLow,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 8, 8, 0),
            child: SizedBox(
              height: 40,
              child: Row(
                children: [
                  Expanded(child: Text('Lyrics', style: theme.textTheme.titleMedium)),
                  ListenableBuilder(
                    listenable: player,
                    builder: (_, _) => switch (player.trackId) {
                      null => const SizedBox.shrink(),
                      final track => IconButton(
                        tooltip: 'Edit the lyrics',
                        iconSize: 18,
                        icon: const Icon(Icons.edit_outlined),
                        onPressed: () => onEdit(track),
                      ),
                    },
                  ),
                ],
              ),
            ),
          ),
          Expanded(
            child: LyricsView(model: model, player: player),
          ),
        ],
      ),
    );
  }
}

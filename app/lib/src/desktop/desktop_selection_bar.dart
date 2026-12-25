import 'package:material_ui/material_ui.dart';

import '../theme.dart';

const selectionBarMargin = 16.0;
const _height = 50.0;

/// What the bar covers of the list below it.
const selectionBarSpace = _height + 2 * selectionBarMargin;

/// Floats over the list while several songs are selected.
class DesktopSelectionBar extends StatelessWidget {
  const DesktopSelectionBar({
    super.key,
    required this.count,
    required this.onPlay,
    required this.onPlayNext,
    required this.onEnqueue,
    required this.onAddToPlaylist,
    required this.onEditTags,
    required this.onFindInfo,
    required this.onClear,
  });

  final int count;
  final VoidCallback onPlay;
  final VoidCallback onPlayNext;
  final VoidCallback onEnqueue;
  final VoidCallback onAddToPlaylist;
  final VoidCallback onEditTags;
  final VoidCallback onFindInfo;
  final VoidCallback onClear;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final labels = constraints.maxWidth >= 780;
      // The list keeps the keyboard, so that the selection can go on after a click here.
      Widget action(IconData icon, String label, VoidCallback onTap) => labels
          ? TextButton.icon(
              style: TextButton.styleFrom(foregroundColor: SviriColors.peach),
              onPressed: onTap,
              icon: Icon(icon, size: 20),
              label: Text(label),
            )
          : IconButton(
              tooltip: label,
              color: SviriColors.peach,
              onPressed: onTap,
              icon: Icon(icon, size: 20),
            );
      return Center(
        child: Material(
          color: SviriColors.deep,
          elevation: 6,
          borderRadius: BorderRadius.circular(14),
          child: SizedBox(
            height: _height,
            child: ExcludeFocus(
              child: Row(
                mainAxisSize: MainAxisSize.min,
                spacing: 4,
                children: [
                  Padding(
                    padding: const EdgeInsets.only(left: 18, right: 10),
                    child: Text(
                      '$count selected',
                      style: const TextStyle(
                        color: SviriColors.onSide,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                  action(Icons.play_arrow, 'Play', onPlay),
                  action(Icons.playlist_play, 'Play next', onPlayNext),
                  action(Icons.queue_music, 'Queue', onEnqueue),
                  action(Icons.playlist_add, 'Playlist', onAddToPlaylist),
                  action(Icons.edit_outlined, 'Edit tags', onEditTags),
                  action(Icons.travel_explore, 'Find info', onFindInfo),
                  IconButton(
                    tooltip: 'Clear the selection',
                    color: SviriColors.onSide,
                    onPressed: onClear,
                    icon: const Icon(Icons.close, size: 20),
                  ),
                  const SizedBox(width: 6),
                ],
              ),
            ),
          ),
        ),
      );
    },
  );
}

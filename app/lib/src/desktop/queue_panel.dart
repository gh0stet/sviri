import 'dart:math';

import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../feedback.dart';
import '../library_model.dart';
import '../playlist_actions.dart';
import 'desktop_player.dart';

const _rowHeight = 48.0;

/// Everything in the queue, in the order it plays.
class QueuePanel extends StatefulWidget {
  const QueuePanel({super.key, required this.model, required this.player});

  final LibraryModel model;
  final DesktopPlayer player;

  @override
  State<QueuePanel> createState() => _QueuePanelState();
}

class _QueuePanelState extends State<QueuePanel> {
  late final ScrollController _scroll;

  DesktopPlayer get player => widget.player;

  @override
  void initState() {
    super.initState();
    // Starts at the current track, with one row of what came before.
    final current = player.queueItem;
    final index = current == null ? 0 : player.queue.indexOf(current);
    _scroll = ScrollController(initialScrollOffset: max(0, index - 1) * _rowHeight);
  }

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  Future<void> _saveAsPlaylist() => attempt(context, 'save the queue', () async {
    final tracks = await player.queueTracks();
    if (tracks.isEmpty) throw 'None of its songs are in the library';
    if (mounted) await newPlaylist(context, widget.model, tracks: tracks);
  });

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Material(
      color: theme.colorScheme.surfaceContainerLow,
      child: ListenableBuilder(
        listenable: player,
        builder: (context, _) => Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 8, 8, 0),
              child: SizedBox(
                height: 40,
                child: Row(
                  children: [
                    Expanded(child: Text('Queue', style: theme.textTheme.titleMedium)),
                    if (player.queue.isNotEmpty) ...[
                      IconButton(
                        tooltip: 'Save the queue as a playlist',
                        iconSize: 18,
                        icon: const Icon(Icons.playlist_add),
                        onPressed: _saveAsPlaylist,
                      ),
                      IconButton(
                        tooltip: 'Clear the queue',
                        iconSize: 18,
                        icon: const Icon(Icons.clear_all),
                        onPressed: player.clearQueue,
                      ),
                    ],
                  ],
                ),
              ),
            ),
            Expanded(
              child: player.queue.isEmpty
                  ? const Center(child: Text('Play something to fill the queue'))
                  : ReorderableListView.builder(
                      scrollController: _scroll,
                      buildDefaultDragHandles: false,
                      itemExtent: _rowHeight,
                      itemCount: player.queue.length,
                      onReorderItem: (from, to) => player.moveInQueue(player.queue[from], to),
                      itemBuilder: _row,
                    ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _row(BuildContext context, int index) {
    final theme = Theme.of(context);
    final item = player.queue[index];
    final track = player.queueRow(item);
    final current = item == player.queueItem;
    final title = theme.textTheme.bodyMedium!;
    return Material(
      key: ValueKey(item),
      color: current ? theme.colorScheme.secondaryContainer : Colors.transparent,
      child: InkWell(
        canRequestFocus: false,
        onDoubleTap: () => player.jumpTo(item),
        child: Padding(
          padding: const EdgeInsets.only(left: 4, right: 4),
          child: Row(
            children: [
              ReorderableDragStartListener(
                index: index,
                child: const MouseRegion(
                  cursor: SystemMouseCursors.grab,
                  child: Padding(
                    padding: EdgeInsets.symmetric(horizontal: 4, vertical: 12),
                    child: Icon(Icons.drag_indicator, size: 18),
                  ),
                ),
              ),
              Cover(path: track?.cover, size: 36),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.center,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      player.queueTitle(item),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: current ? title.copyWith(fontWeight: FontWeight.bold) : title,
                    ),
                    if (track != null && track.artist.isNotEmpty)
                      Text(
                        track.artist,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: theme.textTheme.bodySmall,
                      ),
                  ],
                ),
              ),
              IconButton(
                tooltip: 'Remove from the queue',
                iconSize: 16,
                icon: const Icon(Icons.close),
                onPressed: () => player.removeFromQueue(item),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

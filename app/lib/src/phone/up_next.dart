import 'dart:async';

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../android_player.dart';
import '../playlist_actions.dart';
import 'computer_up_next.dart';
import 'library_tab.dart' show Empty;
import 'phone_app.dart';
import 'phone_theme.dart';
import 'song_tile.dart';

/// What plays after the current song on this phone.
class UpNext extends StatefulWidget {
  const UpNext({super.key});

  @override
  State<UpNext> createState() => _UpNextState();
}

class _UpNextState extends State<UpNext> {
  late final PhoneApp app = PhoneApp.of(context);
  AndroidPlayer get here => app.player.here;

  List<int> _ids = const [];
  SongRows? _rows;

  SongRows _rowsOf(List<int> ids) {
    if (_rows case final rows? when identical(ids, _ids)) return rows;
    _ids = ids;
    return _rows = SongRows(app.library, Int64List.fromList(ids));
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: app.player,
    builder: (context, _) {
      if (app.player.computer != null) {
        final queue = app.player.computerQueue;
        if (queue != null) return ComputerUpNext(queue: queue);
        return Empty('To see here what is up next, update Sviri on ${app.player.computerName}.');
      }
      final first = here.queueIndex + 1;
      final ids = here.queueIds;
      final rows = _rowsOf(ids);
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _top(context),
          Expanded(
            child: first >= ids.length
                ? const Empty('Nothing is up next')
                : ReorderableListView.builder(
                    itemExtent: songHeight,
                    itemCount: ids.length - first,
                    buildDefaultDragHandles: false,
                    proxyDecorator: raisedRow,
                    onReorderItem: (from, to) =>
                        unawaited(here.moveInQueue(first + from, first + to)),
                    itemBuilder: (context, index) => _row(rows, first + index, index),
                  ),
          ),
        ],
      );
    },
  );

  Widget _top(BuildContext context) => QueueTop(
    device: 'this phone',
    source: here.source,
    buttons: [
      IconButton(
        tooltip: 'Save as a playlist',
        icon: const Icon(Icons.playlist_add),
        onPressed: here.queueIds.isEmpty
            ? null
            : () => newPlaylist(context, app.model, tracks: Int64List.fromList(here.queueIds)),
      ),
      IconButton(
        tooltip: 'Clear what is up next',
        icon: const Icon(Icons.delete_outline),
        onPressed: here.queueIndex + 1 >= here.queueIds.length ? null : here.clearQueue,
      ),
    ],
  );

  Widget _row(SongRows rows, int place, int index) {
    // A song can be in the queue twice, and its place changes when another one moves.
    final song = rows.ids.inner[place];
    var before = 0;
    for (var i = here.queueIndex + 1; i < place; i++) {
      if (rows.ids.inner[i] == song) before++;
    }
    final key = ValueKey((song, before));
    final track = rows[place];
    if (track == null) return SizedBox(key: key);
    return SongTile(
      key: key,
      track: track,
      playing: false,
      onTap: () => here.jumpInQueue(place),
      onMore: () => app.showSong(
        track,
        inPlayer: true,
        onRemoveFromQueue: () => unawaited(here.removeFromQueue(place)),
      ),
      handle: QueueHandle(index),
    );
  }
}

/// Says where the queue plays and what it was started from.
class QueueTop extends StatelessWidget {
  const QueueTop({super.key, required this.device, required this.source, this.buttons = const []});

  final String device;
  final String source;
  final List<Widget> buttons;

  @override
  Widget build(BuildContext context) {
    final strong = TextStyle(fontWeight: FontWeight.w700, color: context.colors.onSurface);
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 4, 8, 4),
      child: ConstrainedBox(
        constraints: const BoxConstraints(minHeight: 48),
        child: Row(
          children: [
            Expanded(
              child: Text.rich(
                TextSpan(
                  children: [
                    const TextSpan(text: 'On '),
                    TextSpan(text: device, style: strong),
                    if (source.isNotEmpty) ...[
                      const TextSpan(text: ', from '),
                      TextSpan(text: source, style: strong),
                    ],
                  ],
                ),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(fontSize: 14, color: context.colors.onSurfaceVariant),
              ),
            ),
            ...buttons,
          ],
        ),
      ),
    );
  }
}

/// Moves the song at [index] in a list that can be reordered.
class QueueHandle extends StatelessWidget {
  const QueueHandle(this.index, {super.key});

  final int index;

  @override
  Widget build(BuildContext context) => ReorderableDragStartListener(
    index: index,
    child: const Padding(
      padding: EdgeInsets.symmetric(horizontal: 12, vertical: 18),
      child: Icon(Icons.drag_handle, semanticLabel: 'Move'),
    ),
  );
}

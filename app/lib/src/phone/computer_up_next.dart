import 'dart:async';

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../feedback.dart' show countSongs;
import '../rust/api/library.dart';
import '../rust/api/player.dart' show MixFilter;
import '../rust/api/sync.dart';
import 'library_tab.dart' show Empty;
import 'phone_app.dart';
import 'phone_theme.dart';
import 'song_tile.dart';
import 'up_next.dart';

/// What plays after the current song on the computer: the user's own songs, and below them what
/// autoplay has picked there.
class ComputerUpNext extends StatefulWidget {
  const ComputerUpNext({super.key, required this.queue});

  final ComputerQueue queue;

  @override
  State<ComputerUpNext> createState() => _ComputerUpNextState();
}

class _ComputerUpNextState extends State<ComputerUpNext> {
  late final PhoneApp app = PhoneApp.of(context);
  List<ComputerQueueItem> get _items => widget.queue.items;
  int get _own => widget.queue.own;

  /// By track, for the covers and the menus.
  Map<int, TrackRow>? _rows;

  @override
  void didUpdateWidget(ComputerUpNext old) {
    super.didUpdateWidget(old);
    if (!identical(old.queue, widget.queue)) _rows = null;
  }

  Map<int, TrackRow> get _known => _rows ??= {
    for (final row in app.library.rows(
      ids: Int64List.fromList([for (final item in _items) ?item.trackId]),
    ))
      row.id: row,
  };

  @override
  Widget build(BuildContext context) {
    final queue = widget.queue;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        QueueTop(device: app.player.computerName, source: app.player.source),
        Expanded(
          child: _items.isEmpty
              ? const Empty('Nothing is up next')
              : CustomScrollView(
                  slivers: [
                    SliverReorderableList(
                      itemExtent: songHeight,
                      itemCount: _own,
                      proxyDecorator: raisedRow,
                      onReorderItem: _move,
                      itemBuilder: (context, index) => _row(index),
                    ),
                    if (_items.length > _own) ...[
                      SliverToBoxAdapter(child: _Autoplay(queue: queue)),
                      SliverFixedExtentList.builder(
                        itemExtent: songHeight,
                        itemCount: _items.length - _own,
                        itemBuilder: (context, index) => _row(_own + index),
                      ),
                    ],
                    if (queue.more > 0)
                      SliverToBoxAdapter(
                        child: Padding(
                          padding: const EdgeInsets.all(20),
                          child: Text(
                            'and ${countSongs(queue.more)} more',
                            textAlign: TextAlign.center,
                            style: TextStyle(color: context.colors.onSurfaceVariant),
                          ),
                        ),
                      ),
                  ],
                ),
        ),
      ],
    );
  }

  void _move(int from, int to) {
    if (from == to) return;
    final item = _items[from].item;
    // In the list without the song.
    final before = to == 0 ? null : _items[to - 1 < from ? to - 1 : to].item;
    unawaited(app.player.moveOnComputer(item, after: before));
  }

  Widget _row(int index) {
    final item = _items[index];
    final track = _known[item.trackId];
    return Material(
      key: ValueKey(item.item),
      type: MaterialType.transparency,
      child: SongTile(
        track: track ?? _unknown(item),
        playing: false,
        onTap: () => unawaited(app.player.jumpOnComputer(item.item)),
        onMore: track == null
            ? null
            : () => app.showSong(
                track,
                inPlayer: true,
                onRemoveFromQueue: () => unawaited(app.player.removeOnComputer(item.item)),
              ),
        handle: index < _own ? QueueHandle(index) : null,
      ),
    );
  }

  /// A song that is not in the library of this phone, such as one that came there after the last sync.
  TrackRow _unknown(ComputerQueueItem item) => TrackRow(
    id: 0,
    title: item.title,
    artist: item.artist,
    album: '',
    folder: '',
    durationMs: item.durationMs,
    place: TrackPlace.computer,
    unavailable: false,
    rating: 0,
    playCount: 0,
  );
}

/// Above what autoplay has picked, with what it picks from.
class _Autoplay extends StatelessWidget {
  const _Autoplay({required this.queue});

  final ComputerQueue queue;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(20, 16, 20, 10),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const Text('Autoplay', style: TextStyle(fontSize: 16, fontWeight: FontWeight.w700)),
        Text(
          'More like this from the computer',
          style: TextStyle(fontSize: 13.5, color: context.colors.onSurfaceVariant),
        ),
        const SizedBox(height: 10),
        SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          clipBehavior: Clip.none,
          child: Row(
            spacing: 8,
            children: [
              _chip(context, MixFilter.all, 'All'),
              _chip(context, MixFilter.favourites, 'Favourites'),
              _chip(context, MixFilter.rarelyPlayed, 'Rarely played'),
              if (queue.topic.isNotEmpty) _chip(context, MixFilter.similar, queue.topic),
            ],
          ),
        ),
      ],
    ),
  );

  Widget _chip(BuildContext context, MixFilter filter, String label) {
    final chosen = queue.filter == filter;
    return ChoiceChip(
      label: Text(label),
      selected: chosen,
      showCheckmark: false,
      shape: const StadiumBorder(),
      side: BorderSide(color: chosen ? context.chosen : context.colors.outline),
      backgroundColor: Colors.transparent,
      selectedColor: context.chosen,
      labelStyle: TextStyle(
        fontWeight: FontWeight.w600,
        color: chosen ? context.onChosen : context.colors.onSurface,
      ),
      onSelected: (_) => unawaited(PhoneApp.of(context).player.setComputerMix(filter)),
    );
  }
}

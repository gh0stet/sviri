import 'dart:async';

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../feedback.dart';
import '../library_model.dart';
import '../playlist_actions.dart';
import '../rust/api/playlists.dart';
import '../track_list.dart';
import 'library_tab.dart' show Empty;
import 'parts.dart';
import 'phone_app.dart';
import 'phone_theme.dart';
import 'songs_page.dart';

/// All playlists, and the open one.
class PlaylistsTab extends StatefulWidget {
  const PlaylistsTab({super.key});

  @override
  State<PlaylistsTab> createState() => _PlaylistsTabState();
}

class _PlaylistsTabState extends State<PlaylistsTab> {
  late final PhoneApp app = PhoneApp.of(context);
  LibraryModel get model => app.model;

  /// Opens again when the user comes back from another tab.
  int? _open;

  @override
  void initState() {
    super.initState();
    app.tab.addListener(_onTab);
    model.addListener(_onModel);
    _onModel();
  }

  @override
  void dispose() {
    app.tab.removeListener(_onTab);
    model.removeListener(_onModel);
    super.dispose();
  }

  void _onTab() {
    if (app.tab.value != PhoneTab.playlists || model.playlist != null) return;
    if (_open case final open?) model.openPlaylist(open);
  }

  void _onModel() {
    if (model.playlist case final playlist?) {
      _open = playlist.id;
    } else if (app.tab.value == PhoneTab.playlists) {
      _open = null;
    }
  }

  @override
  Widget build(BuildContext context) => Material(
    color: context.colors.surface,
    child: SafeArea(
      bottom: false,
      child: ListenableBuilder(
        listenable: model,
        builder: (context, _) => switch (model.playlist) {
          null => const _AllPlaylists(),
          final playlist => _OpenPlaylist(key: ValueKey(playlist.id), playlist: playlist),
        },
      ),
    ),
  );
}

/// The songs of a playlist, as far as a list of playlists shows them.
typedef _Summary = ({int count, List<String> covers});

Future<_Summary> _summary(PhoneApp app, Int64List ids) async {
  final covers = <String>{};
  // Four different ones are enough. A very long playlist with few covers is not read to its end.
  for (var start = 0; start < ids.length && start < 64 && covers.length < 4; start += 16) {
    final rows = app.library.rows(ids: Int64List.fromList([...ids.inner.skip(start).take(16)]));
    covers.addAll(rows.map((row) => row.cover).nonNulls);
  }
  return (count: ids.length, covers: [...covers.take(4)]);
}

class _AllPlaylists extends StatefulWidget {
  const _AllPlaylists();

  @override
  State<_AllPlaylists> createState() => _AllPlaylistsState();
}

class _AllPlaylistsState extends LibraryPageState<_AllPlaylists, List<(Playlist, _Summary)>> {
  @override
  String get backLabel => 'Playlists';

  @override
  Future<List<(Playlist, _Summary)>?> load() async => [
    for (final playlist in app.model.playlists)
      (playlist, await _summary(app, await app.library.playlistTracks(playlist: playlist.id))),
  ];

  @override
  Widget build(BuildContext context) =>
      data == null ? const SizedBox.expand() : page(context, data!);

  @override
  Widget page(BuildContext context, List<(Playlist, _Summary)> data) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      const TabHeader(title: 'Playlists'),
      Padding(
        padding: const EdgeInsets.fromLTRB(20, 2, 20, 12),
        child: Row(
          spacing: 10,
          children: [
            Expanded(
              child: LargeButton(
                label: 'New playlist',
                icon: Icons.add,
                quiet: true,
                height: 48,
                onPressed: () => newPlaylist(app.context, app.model),
              ),
            ),
            Expanded(
              child: LargeButton(
                label: 'New smart',
                icon: Icons.auto_awesome_outlined,
                quiet: true,
                height: 48,
                onPressed: () => newSmartPlaylist(app.context, app.model),
              ),
            ),
          ],
        ),
      ),
      Expanded(
        child: data.isEmpty
            ? const Empty(
                'No playlists yet.\nA smart playlist fills itself, for example with your best '
                'rated songs.',
              )
            : ListView.builder(
                itemExtent: 75,
                itemCount: data.length,
                itemBuilder: (_, index) {
                  final (playlist, summary) = data[index];
                  return ItemTile(
                    key: ValueKey(playlist.id),
                    height: 75,
                    leading: _PlaylistCover(playlist: playlist, summary: summary, size: 54),
                    title: playlist.name,
                    subtitle: [
                      if (playlist.smart) 'Smart playlist',
                      countSongs(summary.count),
                    ].join(', '),
                    trailing: PlaylistMenu(playlist: playlist),
                    onTap: () => app.model.openPlaylist(playlist.id),
                  );
                },
              ),
      ),
    ],
  );
}

/// The covers of the first songs, or a sign for a playlist that has none.
class _PlaylistCover extends StatelessWidget {
  const _PlaylistCover({required this.playlist, required this.summary, required this.size});

  final Playlist playlist;
  final _Summary? summary;
  final double size;

  @override
  Widget build(BuildContext context) {
    final covers = summary?.covers ?? const [];
    final radius = size / 6;
    if (playlist.smart && size < 100 || covers.isEmpty) {
      return Container(
        width: size,
        height: size,
        decoration: BoxDecoration(
          color: context.quietButton,
          borderRadius: BorderRadius.circular(radius),
        ),
        child: Icon(
          playlist.smart ? Icons.auto_awesome_outlined : Icons.queue_music,
          size: size * 0.45,
          color: context.colors.primary,
        ),
      );
    }
    if (covers.length < 4) return Cover(path: covers.first, size: size, radius: radius);
    return ClipRRect(
      borderRadius: BorderRadius.circular(radius),
      child: SizedBox.square(
        dimension: size,
        child: GridView.count(
          crossAxisCount: 2,
          padding: EdgeInsets.zero,
          physics: const NeverScrollableScrollPhysics(),
          children: [for (final cover in covers) Cover(path: cover, size: size / 2, radius: 0)],
        ),
      ),
    );
  }
}

class PlaylistMenu extends StatelessWidget {
  const PlaylistMenu({super.key, required this.playlist});

  final Playlist playlist;

  @override
  Widget build(BuildContext context) {
    final app = PhoneApp.of(context);
    final model = app.model;
    return PopupMenuButton<VoidCallback>(
      tooltip: 'Playlist options',
      icon: const Icon(Icons.more_horiz),
      onSelected: (action) => action(),
      itemBuilder: (_) => [
        if (playlist.smart) ...[
          PopupMenuItem(
            value: () => editRules(app.context, model, playlist),
            child: const Text('Edit rules'),
          ),
          PopupMenuItem(
            value: () => keepCurrentSongs(app.context, model, playlist),
            child: const Text('Save the current songs as a playlist'),
          ),
        ],
        PopupMenuItem(
          value: () => renamePlaylist(app.context, model, playlist),
          child: const Text('Rename'),
        ),
        PopupMenuItem(
          value: () => deletePlaylist(app.context, model, playlist),
          child: const Text('Delete'),
        ),
      ],
    );
  }
}

class _OpenPlaylist extends StatefulWidget {
  const _OpenPlaylist({super.key, required this.playlist});

  final Playlist playlist;

  @override
  State<_OpenPlaylist> createState() => _OpenPlaylistState();
}

class _OpenPlaylistState extends State<_OpenPlaylist> {
  late final PhoneApp app = PhoneApp.of(context);

  /// One for each of the two lists, which cannot share one. They take over the place in the list.
  ScrollController _scroll = ScrollController();

  /// Shows the handles to move songs with.
  bool _arranging = false;
  Int64List? _summarised;
  _Summary? _songs;
  bool _elsewhere = false;

  LibraryModel get model => app.model;

  void _arrange(bool arranging) {
    final old = _scroll;
    _scroll = ScrollController(initialScrollOffset: old.hasClients ? old.offset : 0);
    WidgetsBinding.instance.addPostFrameCallback((_) => old.dispose());
    setState(() => _arranging = arranging);
  }

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  Future<void> _readSummary() async {
    final ids = model.ids;
    if (!model.settled || identical(ids, _summarised)) return;
    _summarised = ids;
    final songs = await _summary(app, ids);
    final here = await app.library.playableOffline(ids: ids);
    if (!mounted || !identical(ids, _summarised)) return;
    setState(() {
      _songs = songs;
      _elsewhere = here.length < ids.length;
    });
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([model, app.selection]),
    builder: (context, _) {
      unawaited(_readSummary());
      final playlist = widget.playlist;
      final selection = app.selection;
      final picking = selection.active;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          BackHeader(
            label: 'Playlists',
            onBack: () => model.show(LibraryView.songs),
            keys: () => model.keys,
            actions: [
              if (playlist.smart)
                IconButton(
                  tooltip: 'Edit rules',
                  icon: const Icon(Icons.edit_outlined),
                  onPressed: () => editRules(app.context, model, playlist),
                )
              else if (_arranging)
                TextButton(onPressed: () => _arrange(false), child: const Text('Done'))
              else
                IconButton(
                  tooltip: 'Move songs',
                  icon: const Icon(Icons.edit_outlined),
                  onPressed: model.length < 2 ? null : () => _arrange(true),
                ),
              PlaylistMenu(playlist: playlist),
            ],
          ),
          if (!picking && !_arranging) ...[
            _top(),
            SongsButtons(ids: model.ids, source: playlist.name, elsewhere: _elsewhere),
            const Divider(),
          ],
          Expanded(
            child: !model.settled
                ? const SizedBox.shrink()
                : model.length == 0
                ? Empty(
                    model.phoneOnly
                        ? 'No songs of this playlist are on this phone'
                        : playlist.smart
                        ? 'No songs match the rules now'
                        : 'This playlist is empty',
                  )
                : TrackList(
                    model: model,
                    controller: _scroll,
                    onTap: (index) => picking
                        ? selection.toggle(model.keys[index])
                        : app.player.playFrom(model, index),
                    onLongPress: picking || _arranging
                        ? null
                        : (index) => selection.start(
                            key: model.keys[index],
                            inPlaylist: model.arrangeable,
                          ),
                    onMore: (index) {
                      final track = model.row(index);
                      if (track == null) return;
                      app.showSong(track, place: model.arrangeable ? model.keys[index] : null);
                    },
                    onMove: _arranging && model.arrangeable
                        ? (index, to) => attempt(
                            app.context,
                            'move it',
                            () => model.moveItems([model.keys[index]], to),
                          )
                        : null,
                    isSelected: picking ? (index) => selection.contains(model.keys[index]) : null,
                  ),
          ),
        ],
      );
    },
  );

  Widget _top() {
    final playlist = widget.playlist;
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 4, 20, 16),
      child: Row(
        spacing: 18,
        children: [
          _PlaylistCover(playlist: playlist, summary: _songs, size: 116),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  playlist.name,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    fontSize: 25,
                    height: 1.2,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.4,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  [
                    if (playlist.smart) 'Smart playlist',
                    if (model.settled) countSongs(model.length),
                  ].join(', '),
                  style: TextStyle(fontSize: 14, color: context.colors.onSurfaceVariant),
                ),
                if (!playlist.smart)
                  TextButton.icon(
                    style: TextButton.styleFrom(padding: const EdgeInsets.only(right: 12)),
                    onPressed: () => app.pickSongsFor(playlist),
                    icon: const Icon(Icons.add, size: 20),
                    label: const Text('Add songs'),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

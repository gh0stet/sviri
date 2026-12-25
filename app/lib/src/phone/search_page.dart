import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../feedback.dart';
import '../rust/api/discover.dart';
import '../rust/api/playlists.dart';
import 'library_tab.dart' show Empty;
import 'parts.dart';
import 'phone_app.dart';
import 'phone_theme.dart';
import 'song_tile.dart';
import 'songs_page.dart';

enum _Kind {
  all('All'),
  songs('Songs'),
  albums('Albums'),
  artists('Artists'),
  folders('Folders'),
  playlists('Playlists');

  const _Kind(this.label);

  final String label;
}

/// One search over songs, albums, artists, folders and playlists.
class SearchPage extends StatefulWidget {
  const SearchPage({super.key});

  @override
  State<SearchPage> createState() => _SearchPageState();
}

class _SearchPageState extends State<SearchPage> {
  /// How many of each kind "All" shows.
  static const _few = 4;

  late final PhoneApp app = PhoneApp.of(context);
  final _text = TextEditingController();
  final _focus = FocusNode();
  _Kind _kind = _Kind.all;
  Found? _found;
  SongRows? _songs;
  int _searches = 0;

  @override
  void initState() {
    super.initState();
    app.model.addListener(_search);
    app.searching = true;
  }

  @override
  void dispose() {
    app.model.removeListener(_search);
    app.searching = false;
    _text.dispose();
    _focus.dispose();
    super.dispose();
  }

  Future<void> _search() async {
    final search = ++_searches;
    final text = _text.text.trim();
    final found = text.isEmpty ? null : await app.library.find(text: text);
    // A slower, older search must not replace the result of a newer one.
    if (!mounted || search != _searches) return;
    setState(() {
      _found = found;
      _songs = found == null ? null : SongRows(app.library, found.trackIds);
    });
  }

  /// Picking songs is all that can be done while they are picked.
  bool get _songsOnly => app.selection.active;

  @override
  Widget build(BuildContext context) => Material(
    color: context.colors.surface,
    child: SafeArea(
      bottom: false,
      child: ListenableBuilder(
        listenable: app.selection,
        builder: (context, _) => Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(6, 6, 16, 12),
              child: Row(
                children: [
                  IconButton(
                    tooltip: 'Back',
                    icon: const Icon(Icons.arrow_back_ios_new, size: 20),
                    onPressed: () => Navigator.pop(context),
                  ),
                  Expanded(child: _field()),
                ],
              ),
            ),
            if (_songsOnly)
              Padding(
                padding: const EdgeInsets.fromLTRB(20, 0, 8, 6),
                child: Row(
                  children: [
                    Expanded(
                      child: Text(
                        '${app.selection.length} selected',
                        style: const TextStyle(fontSize: 16, fontWeight: FontWeight.w600),
                      ),
                    ),
                    TextButton(onPressed: app.endSelection, child: const Text('Cancel')),
                  ],
                ),
              )
            else
              Choices(
                value: _kind,
                choices: {for (final kind in _Kind.values) kind: kind.label},
                onChanged: (kind) => setState(() => _kind = kind),
              ),
            Expanded(child: _results()),
          ],
        ),
      ),
    ),
  );

  Widget _field() => TextField(
    controller: _text,
    focusNode: _focus,
    autofocus: true,
    onChanged: (_) => _search(),
    textInputAction: TextInputAction.search,
    textAlignVertical: TextAlignVertical.center,
    decoration: InputDecoration(
      hintText: 'Songs, albums, artists, folders',
      prefixIcon: Icon(Icons.search, color: context.colors.onSurfaceVariant),
      suffixIcon: ValueListenableBuilder(
        valueListenable: _text,
        builder: (_, value, _) => value.text.isEmpty
            ? const SizedBox.shrink()
            : IconButton(
                tooltip: 'Clear search',
                icon: const Icon(Icons.close),
                onPressed: () {
                  _text.clear();
                  _focus.requestFocus();
                  _search();
                },
              ),
      ),
    ),
  );

  Widget _results() {
    final (found, songs) = (_found, _songs);
    if (found == null || songs == null) return const SizedBox.shrink();
    bool shows(_Kind kind) =>
        _songsOnly ? kind == _Kind.songs : _kind == _Kind.all || _kind == kind;
    final all = _kind == _Kind.all && !_songsOnly;

    /// The part for one kind, or nothing if it is empty.
    List<Widget> part<T>(_Kind kind, List<T> items, Widget Function(T item) tile) => [
      if (shows(kind) && items.isNotEmpty) ...[
        SliverToBoxAdapter(child: _title(kind, items.length)),
        SliverList.list(children: [for (final item in all ? items.take(_few) : items) tile(item)]),
      ],
    ];

    void open(Widget page) => app.openPage(page);
    final parts = <Widget>[
      if (shows(_Kind.songs) && songs.length > 0) ...[
        if (!_songsOnly) SliverToBoxAdapter(child: _title(_Kind.songs, songs.length)),
        SongSliver(rows: songs, source: 'Search', count: all ? _few : null),
      ],
      ...part(
        _Kind.albums,
        found.albums,
        (album) => ItemTile(
          leading: Cover(path: album.cover, size: 44, radius: 8),
          title: album.title,
          subtitle: album.artist ?? 'Various artists',
          onTap: () => open(AlbumPage(album: album, from: 'Search')),
        ),
      ),
      ...part(
        _Kind.artists,
        found.artists,
        (artist) => ItemTile(
          leading: Cover(path: artist.cover, size: 44, radius: 22),
          title: artist.name,
          subtitle: countSongs(artist.trackIds.length),
          onTap: () => open(ArtistPage(artist: artist, from: 'Search')),
        ),
      ),
      ...part(
        _Kind.folders,
        found.folders,
        (folder) => ItemTile(
          leading: const IconCover(Icons.folder_outlined),
          title: folder.name,
          subtitle: countSongs(folder.trackCount),
          onTap: () => open(FolderPage(folder: folder, from: 'Search')),
        ),
      ),
      ...part(
        _Kind.playlists,
        found.playlists,
        (playlist) => ItemTile(
          leading: IconCover(playlist.smart ? Icons.auto_awesome_outlined : Icons.queue_music),
          title: playlist.name,
          subtitle: playlist.smart ? 'Smart playlist' : 'Playlist',
          onTap: () => _openPlaylist(playlist),
        ),
      ),
    ];
    if (parts.isEmpty) return const Empty('No matches');
    return CustomScrollView(
      keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
      slivers: [
        ...parts,
        const SliverToBoxAdapter(child: SizedBox(height: 16)),
      ],
    );
  }

  void _openPlaylist(Playlist playlist) {
    app.showTab(PhoneTab.playlists);
    app.model.openPlaylist(playlist.id);
  }

  Widget _title(_Kind kind, int count) => SectionTitle(
    kind.label,
    onViewAll: _kind == _Kind.all && count > _few ? () => setState(() => _kind = kind) : null,
  );
}

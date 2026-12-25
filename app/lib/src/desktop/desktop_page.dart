import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../feedback.dart';
import '../format.dart';
import '../library_model.dart';
import '../playlist_actions.dart';
import '../rust/api/library.dart';
import '../rust/api/playlists.dart';
import '../search_field.dart';
import '../settings.dart';
import '../settings/desktop_settings.dart';
import '../settings/settings_page.dart';
import '../star_rating.dart';
import '../tag_editor.dart';
import '../theme.dart';
import 'desktop_player.dart';
import 'desktop_player_bar.dart';
import 'desktop_selection_bar.dart';
import 'desktop_sync.dart';
import 'folder_bar.dart';
import 'full_screen.dart';
import 'group_grid.dart';
import 'home_view.dart';
import 'now_playing_view.dart';
import 'phones_dialog.dart';
import 'playlist_menu.dart';
import 'side_panel.dart';
import 'sidebar.dart';
import 'song_info.dart';
import 'song_info_dialog.dart';
import 'track_selection.dart';
import 'track_table.dart';
import 'tray.dart';
import 'update_dialog.dart';
import 'updater.dart';

enum _Page { home, list, settings }

class DesktopPage extends StatefulWidget {
  const DesktopPage({
    super.key,
    required this.model,
    required this.player,
    required this.sync,
    required this.settings,
    required this.info,
    this.updater,
    this.tray,
  });

  final LibraryModel model;
  final DesktopPlayer player;
  final DesktopSync sync;
  final Settings settings;
  final SongInfoFinder info;

  /// Null where there is no installer to update with.
  final Updater? updater;

  /// Windows only.
  final Tray? tray;

  @override
  State<DesktopPage> createState() => _DesktopPageState();
}

class _DesktopPageState extends State<DesktopPage> {
  final _scroll = ScrollController();
  final _search = TextEditingController();
  final _searchFocus = FocusNode();
  final _listFocus = FocusNode();

  final _selection = TrackSelection();

  /// What is open next to the current song, which then takes the place of the list.
  SidePanelTab? _panel;

  _Page _page = _Page.home;

  /// See [DesktopPlayer.trackChanges].
  int _trackChanges = 0;

  /// Track to select as soon as the list that has it is there.
  int? _revealWhenLoaded;

  LibraryModel get model => widget.model;
  DesktopPlayer get player => widget.player;

  @override
  void initState() {
    super.initState();
    model.addListener(_onModel);
    player
      ..addListener(_onPlayer)
      ..onQueueReplaced = _offerQueue;
  }

  @override
  void dispose() {
    model.removeListener(_onModel);
    player
      ..removeListener(_onPlayer)
      ..onQueueReplaced = null;
    _scroll.dispose();
    _search.dispose();
    _searchFocus.dispose();
    _listFocus.dispose();
    super.dispose();
  }

  void _onModel() => setState(() {
    if (identical(model.keys, _keys)) return;
    _keys = model.keys;
    _selection.setRows(_keys);
    if (_revealWhenLoaded case final id?) {
      _revealWhenLoaded = null;
      final index = model.ids.inner.indexOf(id);
      // The list has to be on screen before it can scroll.
      if (index >= 0) WidgetsBinding.instance.addPostFrameCallback((_) => _select(index));
    }
  });
  List<int> _keys = const [];

  void _onPlayer() {
    if (player.trackChanges == _trackChanges) return;
    _trackChanges = player.trackChanges;
    model.refreshRows();
  }

  /// Whether songs are on screen, and not albums or artists.
  bool get _showsSongs =>
      model.query.isNotEmpty ||
      model.opened != null ||
      model.view == LibraryView.songs ||
      model.view == LibraryView.playlist ||
      model.view == LibraryView.folder;

  void _offerQueue() => notify(
    context,
    'Your queue was replaced',
    undo: () => attempt(context, 'bring the queue back', player.undoPlay),
  );

  void _togglePanel(SidePanelTab? panel) {
    setState(() => _panel = _panel == panel ? null : panel);
    _listFocus.requestFocus();
  }

  void _closePanel() {
    if (_panel != null) _togglePanel(null);
  }

  Future<void> _fullScreen() async {
    await FullScreen.show(context, model: model, player: player, onRate: _rateCurrent);
    _listFocus.requestFocus();
  }

  void _rateCurrent(int stars) {
    if (player.trackId case final id?) _rate(Int64List.fromList([id]), stars);
  }

  void _toTop() {
    if (_scroll.hasClients) _scroll.jumpTo(0);
  }

  void _setQuery(String query) {
    if (query.isEmpty != model.query.isEmpty) _selection.clear();
    // A search looks through everything, so it starts from the list of all songs.
    if (_page != _Page.list && query.isNotEmpty) {
      _page = _Page.list;
      model.show(LibraryView.songs);
    }
    model.setQuery(query);
    _toTop();
  }

  void _show(LibraryView view, {TrackOrder? order, Playlist? playlist, String folder = ''}) {
    _page = _Page.list;
    _search.clear();
    _selection.clear();
    _closePanel();
    model.show(view, order: order, playlist: playlist, folder: folder);
    _toTop();
    _listFocus.requestFocus();
  }

  void _showPage(_Page page) {
    _search.clear();
    _selection.clear();
    _closePanel();
    // Playlists that are open here would otherwise still take what is done with the keyboard.
    model.show(LibraryView.songs);
    setState(() => _page = page);
    _listFocus.requestFocus();
  }

  Future<void> _playFolder(String path) => attempt(context, 'play it', () async {
    final ids = await model.library.allSongsInFolder(onComputer: false, path: path);
    await player.playIds(ids, from: path.split('/').last);
  });

  Future<void> _enqueueFolder(String path) => attempt(context, 'add it to the queue', () async {
    await player.enqueue(await model.library.allSongsInFolder(onComputer: false, path: path));
  });

  void _open(TrackGroup? group) {
    _selection.clear();
    model.open(group);
    _toTop();
    _listFocus.requestFocus();
  }

  /// [ids] are the tracks that were right-clicked. For a single one, the menu also leads to its
  /// album and artist. [places] are theirs in the playlist on screen.
  Future<void> _showMenu(
    Int64List ids,
    Offset position, {
    required VoidCallback onPlay,
    List<int>? places,
  }) {
    Future<void> goTo(LibraryView view) => _goToGroup(ids.inner.single, view);
    // The stars show a rating that all of them share.
    final ratings = ids.length > 200 ? const <int>{} : {for (final id in ids.inner) _ratingOf(id)};
    return showContextMenu(context, position, [
      menuItem('Play', onPlay),
      menuItem('Play next', () => player.playNext(ids)),
      menuItem('Add to queue', () => player.enqueue(ids)),
      if (ids.length == 1)
        menuItem('Start a mix', () {
          final song = model.library.rows(ids: ids).firstOrNull;
          if (song != null) player.startMix(song);
        }),
      const PopupMenuDivider(),
      menuItem('Add to playlist', () => addToPlaylist(context, model, ids)),
      if (places != null) menuItem('Remove from this playlist', () => _removePlaces(places)),
      menuItem('Edit tags', () => editTags(context, model, player, ids)),
      menuItem('Find missing info', () => _findInfo(ids)),
      PopupMenuItem(
        height: 36,
        enabled: false,
        child: Builder(
          builder: (context) => StarRating(
            stars: ratings.length == 1 ? ratings.single : 0,
            size: 22,
            onRate: (stars) => Navigator.pop(context, () => _rate(ids, stars)),
          ),
        ),
      ),
      if (ids.length == 1) ...[
        const PopupMenuDivider(),
        menuItem('Go to album', () => goTo(LibraryView.albums)),
        menuItem('Go to artist', () => goTo(LibraryView.artists)),
      ],
    ]);
  }

  /// Opens the album or artist of a song.
  Future<void> _goToGroup(int track, LibraryView view) async {
    _selection.clear();
    await model.openGroupOf(track, view);
    _page = _Page.list;
    _search.clear();
    _toTop();
  }

  int _ratingOf(int id) =>
      model.library.rows(ids: Int64List.fromList([id])).firstOrNull?.rating ?? 0;

  Future<void> _rate(Int64List ids, int stars) => attempt(context, 'save the rating', () async {
    await model.rate(ids, stars);
    player.refreshTracks();
  });

  Future<void> _findInfo(Int64List tracks) =>
      SongInfoDialog.show(context, widget.info, tracks: tracks);

  Future<void> _removePlaces(List<int> places) => removeFromPlaylist(context, model, places);

  Int64List get _selectedIds =>
      Int64List.fromList([for (final index in _selection.indexes) model.ids.inner[index]]);

  void _play(int index) {
    _select(index);
    player.playFrom(model, index);
  }

  /// A click, or a step with the arrow keys.
  void _select(int index, {bool extend = false, bool toggle = false}) {
    if (model.length == 0) return;
    final row = index.clamp(0, model.length - 1);
    setState(() {
      if (extend) {
        _selection.extendTo(row);
      } else if (toggle) {
        _selection.toggle(row);
      } else {
        _selection.only(row);
      }
    });
    _listFocus.requestFocus();
    if (_scroll.hasClients) _reveal(row);
  }

  void _click(int index) {
    final keys = HardwareKeyboard.instance;
    _select(index, extend: keys.isShiftPressed, toggle: keys.isControlPressed);
  }

  /// Moves rows of the playlist in front of the row at [to]. A selected row takes the rest of the
  /// selection along.
  Future<void> _move(int index, int to) => attempt(context, 'move it', () {
    final key = model.keys[index];
    return model.moveItems(_selection.containsKey(key) ? _selection.keys : [key], to);
  });

  /// Scrolls just enough to show the row.
  void _reveal(int index) {
    final position = _scroll.position;
    final covered = _selection.length > 1 ? selectionBarSpace : 0;
    final top = index * trackRowHeight;
    final bottom = top + trackRowHeight - position.viewportDimension + covered;
    if (position.pixels > top) {
      position.jumpTo(top);
    } else if (position.pixels < bottom) {
      position.jumpTo(bottom);
    }
  }

  void _showCurrentTrack() {
    final id = player.trackId;
    if (id == null) return;
    final index = _showsSongs && _page == _Page.list ? model.ids.inner.indexOf(id) : -1;
    _closePanel();
    if (index >= 0) {
      _select(index);
    } else {
      _revealWhenLoaded = id;
      _show(LibraryView.songs);
    }
  }

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent) return KeyEventResult.ignored;
    if (event.logicalKey == LogicalKeyboardKey.f11) {
      if (event is KeyDownEvent) _fullScreen();
      return KeyEventResult.handled;
    }
    final action = HardwareKeyboard.instance.isControlPressed
        ? _controlKey(event.logicalKey)
        : _searchFocus.hasFocus
        ? _searchKey(event.logicalKey)
        : _listFocus.hasPrimaryFocus
        ? _listKey(event.logicalKey)
        : null;
    if (action == null) return KeyEventResult.ignored;
    action();
    return KeyEventResult.handled;
  }

  VoidCallback? _controlKey(LogicalKeyboardKey key) => switch (key) {
    LogicalKeyboardKey.keyA
        when _listFocus.hasPrimaryFocus && _showsSongs && _page == _Page.list && _panel == null =>
      () => setState(_selection.all),
    LogicalKeyboardKey.keyF => () {
      _closePanel();
      _searchFocus.requestFocus();
      _search.selection = TextSelection(baseOffset: 0, extentOffset: _search.text.length);
    },
    LogicalKeyboardKey.arrowRight => player.next,
    LogicalKeyboardKey.arrowLeft => player.previous,
    LogicalKeyboardKey.arrowUp => () => player.setVolume(player.volume + 5),
    LogicalKeyboardKey.arrowDown => () => player.setVolume(player.volume - 5),
    _ => null,
  };

  VoidCallback? _searchKey(LogicalKeyboardKey key) => switch (key) {
    LogicalKeyboardKey.escape => () {
      _search.clear();
      _setQuery('');
      _listFocus.requestFocus();
    },
    LogicalKeyboardKey.arrowDown => () => _select(0),
    LogicalKeyboardKey.enter ||
    LogicalKeyboardKey.numpadEnter => model.length == 0 ? null : () => _play(0),
    _ => null,
  };

  VoidCallback? _listKey(LogicalKeyboardKey key) {
    if (key == LogicalKeyboardKey.space) return player.toggle;
    if (_panel != null) return key == LogicalKeyboardKey.escape ? _closePanel : null;
    // The rest of the pages use the ordinary keys for moving between buttons.
    if (!_showsSongs || _page != _Page.list) return null;
    final cursor = _selection.cursor;
    final keyboard = HardwareKeyboard.instance;
    if (keyboard.isAltPressed) return _altKey(key);
    if (_stars[key] case final stars?) {
      return _selection.isEmpty ? null : () => _rate(_selectedIds, stars);
    }
    void go(int index) => _select(index, extend: keyboard.isShiftPressed);
    int page() =>
        _scroll.hasClients ? (_scroll.position.viewportDimension / trackRowHeight).floor() : 1;
    return switch (key) {
      LogicalKeyboardKey.escape || LogicalKeyboardKey.backspace => _back,
      LogicalKeyboardKey.delete =>
        !model.arrangeable || _selection.isEmpty ? null : () => _removePlaces(_selection.keys),
      LogicalKeyboardKey.enter ||
      LogicalKeyboardKey.numpadEnter => cursor == null ? null : () => _play(cursor),
      LogicalKeyboardKey.arrowDown => () => go(cursor == null ? 0 : cursor + 1),
      LogicalKeyboardKey.arrowUp => () => go((cursor ?? 0) - 1),
      LogicalKeyboardKey.pageDown => () => go((cursor ?? 0) + page()),
      LogicalKeyboardKey.pageUp => () => go((cursor ?? 0) - page()),
      LogicalKeyboardKey.home => () => go(0),
      LogicalKeyboardKey.end => () => go(model.length - 1),
      _ => null,
    };
  }

  /// Out of an album or artist, or up from a folder.
  VoidCallback? get _back {
    if (model.query.isNotEmpty) return null;
    if (model.opened != null) return () => _open(null);
    if (model.view != LibraryView.folder || !model.folder.contains('/')) return null;
    final parent = model.folder.substring(0, model.folder.lastIndexOf('/'));
    return () => _show(LibraryView.folder, folder: parent);
  }

  static final _stars = {
    LogicalKeyboardKey.digit0: 0,
    LogicalKeyboardKey.digit1: 1,
    LogicalKeyboardKey.digit2: 2,
    LogicalKeyboardKey.digit3: 3,
    LogicalKeyboardKey.digit4: 4,
    LogicalKeyboardKey.digit5: 5,
  };

  /// Alt and an arrow key move the selected songs of a playlist.
  VoidCallback? _altKey(LogicalKeyboardKey key) {
    final rows = _selection.indexes;
    if (!model.arrangeable || rows.isEmpty) return null;
    return switch (key) {
      LogicalKeyboardKey.arrowUp when rows.first > 0 => () => _move(rows.first, rows.first - 1),
      LogicalKeyboardKey.arrowDown when rows.last < model.length - 1 => () => _move(
        rows.last,
        rows.last + 2,
      ),
      _ => null,
    };
  }

  Widget _content() {
    if (_page == _Page.settings) {
      return SettingsColumns(
        columns: desktopSettings(
          settings: widget.settings,
          model: model,
          player: player,
          sync: widget.sync,
          info: widget.info,
          updater: widget.updater,
          tray: widget.tray,
        ),
      );
    }
    if (_page == _Page.home) {
      if (model.libraryEmpty || !model.loaded) return _Empty(model: model);
      return HomeView(
        model: model,
        player: player,
        onOpenAlbum: (album) {
          _show(LibraryView.albums);
          _open(TrackGroup.album(album));
        },
        onOpenFolder: (path) => _show(LibraryView.folder, folder: path),
        onShowAdded: () => _show(LibraryView.songs, order: TrackOrder.recentlyAdded),
        onMenu: (ids, position, onPlay) => _showMenu(ids, position, onPlay: onPlay),
        onRate: _rate,
      );
    }
    final searching = model.query.isNotEmpty;
    if (!_showsSongs && model.length > 0) {
      return GroupGrid(
        key: PageStorageKey(model.view),
        groups: model.groups,
        round: model.view == LibraryView.artists,
        onOpen: _open,
        onMenu: (group, position) => _showMenu(
          group.ids,
          position,
          onPlay: () => player.playIds(group.ids, from: group.title),
        ),
      );
    }
    final list = model.length == 0
        ? _Empty(model: model)
        : _withSelectionBar(
            TrackTable(
              model: model,
              player: player,
              controller: _scroll,
              selection: _selection,
              onSelect: _click,
              onPlay: _play,
              onOrder: (order) => _show(LibraryView.songs, order: order),
              onMenu: (index, position) {
                if (!_selection.containsKey(model.keys[index])) _select(index);
                final ids = _selectedIds;
                _showMenu(
                  ids,
                  position,
                  // A single song brings the rest of the list along, like a double click.
                  onPlay: () => ids.length == 1 ? _play(index) : player.playIds(ids),
                  places: model.arrangeable ? _selection.keys : null,
                );
              },
              onRate: (index, stars) => _rate(Int64List.fromList([model.ids.inner[index]]), stars),
              onMove: _move,
            ),
          );
    if (!searching && model.view == LibraryView.folder) return _folder(list);
    final header = searching ? null : _header();
    if (header == null) return list;
    return Column(
      children: [
        header,
        Expanded(child: list),
      ],
    );
  }

  /// What can be done with several songs, without looking for the menu.
  Widget _withSelectionBar(Widget table) => Stack(
    fit: StackFit.expand,
    children: [
      table,
      if (_selection.length > 1)
        Positioned(
          left: 16,
          right: 16,
          bottom: selectionBarMargin,
          child: DesktopSelectionBar(
            count: _selection.length,
            onPlay: () => player.playIds(_selectedIds),
            onPlayNext: () => player.playNext(_selectedIds),
            onEnqueue: () => player.enqueue(_selectedIds),
            onAddToPlaylist: () => addToPlaylist(context, model, _selectedIds),
            onEditTags: () => editTags(context, model, player, _selectedIds),
            onFindInfo: () => _findInfo(_selectedIds),
            onClear: () => setState(_selection.clear),
          ),
        ),
    ],
  );

  Widget _folder(Widget songs) {
    final path = model.folder;
    final empty = model.length == 0 && model.subfolders.isEmpty;
    final folders = FolderGrid(
      folders: model.subfolders,
      onOpen: (folder) => _show(LibraryView.folder, folder: folder.path),
      onMenu: (folder, position) => showContextMenu(context, position, [
        menuItem('Play', () => _playFolder(folder.path)),
        menuItem('Add to queue', () => _enqueueFolder(folder.path)),
      ]),
    );
    return LayoutBuilder(
      builder: (context, constraints) => Column(
        children: [
          FolderBar(
            path: path,
            onOpen: (path) => _show(LibraryView.folder, folder: path),
            onPlay: empty ? null : () => _playFolder(path),
            onEnqueue: empty ? null : () => _enqueueFolder(path),
          ),
          if (model.length == 0 && model.subfolders.isNotEmpty)
            Expanded(child: folders)
          else ...[
            if (model.subfolders.isNotEmpty)
              // Many folders scroll by themselves, so that the songs below always show.
              ConstrainedBox(
                constraints: BoxConstraints(maxHeight: constraints.maxHeight * 0.4),
                child: folders,
              ),
            Expanded(child: songs),
          ],
        ],
      ),
    );
  }

  /// How long the songs play in all. Null for long lists, because it reads every song.
  String? _playingTime(Int64List ids) {
    if (ids.inner.isEmpty || ids.length > 500) return null;
    final rows = model.library.rows(ids: ids);
    return formatPlayingTime(
      Duration(milliseconds: rows.fold(0, (sum, row) => sum + row.durationMs)),
    );
  }

  /// What is above the songs of an album, artist or playlist.
  Widget? _header() {
    if (model.opened case final opened?) {
      final album = opened.album;
      final artist = album?.artist;
      return _ListHeader(
        title: opened.title,
        artist: artist,
        onArtist: () => _goToGroup(opened.ids.inner.first, LibraryView.artists),
        subtitle: [
          if (album == null)
            opened.subtitle
          else ...[
            if (artist == null) 'Various artists',
            if (album.year case final year?) '$year',
            countSongs(opened.ids.length),
          ],
          ?_playingTime(opened.ids),
        ].join(' · '),
        cover: Cover(path: opened.cover, size: 172, radius: album == null ? 86 : 14),
        onPlay: () => _play(0),
        onShuffle: () => player.playShuffled(opened.ids, from: opened.title),
        onEnqueue: () => player.enqueue(opened.ids),
        onEditTags: album == null ? null : () => editTags(context, model, player, opened.ids),
      );
    }
    final playlist = model.playlist;
    if (model.view != LibraryView.playlist || playlist == null) return null;
    final empty = model.length == 0;
    return _ListHeader(
      title: playlist.name,
      subtitle: [
        playlist.smart ? 'Smart playlist' : 'Playlist',
        if (model.loaded) countSongs(model.length),
        ?_playingTime(model.ids),
      ].join(' · '),
      cover: _PlaylistCover(smart: playlist.smart),
      onPlay: empty ? null : () => _play(0),
      onShuffle: empty ? null : () => player.playShuffled(model.ids, from: playlist.name),
      onEnqueue: empty ? null : () => player.enqueue(model.ids),
      onEditRules: playlist.smart ? () => editRules(context, model, playlist) : null,
      onMenu: (position) =>
          showContextMenu(context, position, playlistMenu(context, model, player, playlist)),
    );
  }

  @override
  Widget build(BuildContext context) => Focus(
    onKeyEvent: _onKey,
    skipTraversal: true,
    child: Scaffold(
      body: Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SizedBox(
            width: 224,
            child: Sidebar(
              model: model,
              player: player,
              home: _page == _Page.home,
              settings: _page == _Page.settings,
              onHome: () => _showPage(_Page.home),
              onShow: _show,
              onPhones: () => PhonesDialog.show(context, widget.sync),
              onSettings: () => _showPage(_Page.settings),
              updater: widget.updater,
              onUpdates: (updater) => UpdateDialog.show(context, updater),
            ),
          ),
          Expanded(
            child: Focus(
              focusNode: _listFocus,
              autofocus: true,
              child: Stack(
                fit: StackFit.expand,
                children: [
                  // Stays where it was scrolled to while the current song is in front of it.
                  Offstage(
                    offstage: _panel != null,
                    child: ExcludeFocus(
                      excluding: _panel != null,
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          _topRow(),
                          Expanded(child: _content()),
                        ],
                      ),
                    ),
                  ),
                  if (_panel != null)
                    NowPlayingView(player: player, onFullScreen: _fullScreen, onRate: _rateCurrent),
                ],
              ),
            ),
          ),
          if (_panel case final panel?)
            SizedBox(
              width: 340,
              child: SidePanel(
                model: model,
                player: player,
                tab: panel,
                onTab: (tab) => setState(() => _panel = tab),
                onClose: _closePanel,
                onEditLyrics: (track) =>
                    editTags(context, model, player, Int64List.fromList([track]), lyrics: true),
              ),
            ),
        ],
      ),
      // Below the body and not in it, so that messages show above it.
      bottomNavigationBar: DesktopPlayerBar(
        player: player,
        onShowTrack: _showCurrentTrack,
        panel: _panel,
        onTogglePanel: _togglePanel,
        onFullScreen: _fullScreen,
        onRate: _rateCurrent,
      ),
    ),
  );

  /// The name of the list, how long it is, and the search.
  Widget _topRow() {
    final theme = Theme.of(context);
    // Albums, artists and playlists have a header of their own.
    final title = _page == _Page.home
        ? 'Home'
        : _page == _Page.settings
        ? 'Settings'
        : model.query.isNotEmpty
        ? 'Search'
        : model.opened != null
        ? null
        : switch (model.view) {
            LibraryView.songs when model.order == TrackOrder.recentlyAdded => 'Recently added',
            LibraryView.songs => 'Songs',
            LibraryView.albums => 'Albums',
            LibraryView.artists => 'Artists',
            LibraryView.playlist => null,
            LibraryView.folder => model.folder.split('/').last,
          };
    return Padding(
      padding: const EdgeInsets.fromLTRB(28, 18, 28, 10),
      child: Row(
        spacing: 14,
        children: [
          if (_back case final back? when _page == _Page.list)
            IconButton(tooltip: 'Back', onPressed: back, icon: const Icon(Icons.arrow_back)),
          if (title != null)
            Flexible(
              flex: 0,
              child: Semantics(
                header: true,
                child: Text(
                  title,
                  maxLines: 1,
                  style: theme.textTheme.headlineLarge!.copyWith(
                    fontSize: 32,
                    fontWeight: FontWeight.w800,
                    height: 1.2,
                  ),
                ),
              ),
            ),
          Expanded(
            child: model.length == 0 || _page != _Page.list
                ? const SizedBox.shrink()
                : Text(
                    _selection.length > 1
                        ? '${_selection.length} of ${countSongs(model.length)} selected'
                        : _showsSongs
                        ? countSongs(model.length)
                        : '${model.groups.length}',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.bodyMedium!.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
          ),
          SizedBox(
            width: 280,
            child: SearchField(
              controller: _search,
              focusNode: _searchFocus,
              onChanged: _setQuery,
              outlined: true,
            ),
          ),
        ],
      ),
    );
  }
}

/// What is open, above its songs.
class _ListHeader extends StatelessWidget {
  const _ListHeader({
    required this.title,
    required this.subtitle,
    required this.cover,
    required this.onPlay,
    required this.onShuffle,
    required this.onEnqueue,
    this.artist,
    this.onArtist,
    this.onEditTags,
    this.onEditRules,
    this.onMenu,
  });

  final String title;
  final String subtitle;
  final Widget cover;
  final VoidCallback? onPlay;
  final VoidCallback? onShuffle;
  final VoidCallback? onEnqueue;

  /// Leads to the artist, in front of [subtitle].
  final String? artist;
  final VoidCallback? onArtist;
  final VoidCallback? onEditTags;
  final VoidCallback? onEditRules;

  /// Called with the place of the button on the screen.
  final ValueChanged<Offset>? onMenu;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final colors = Theme.of(context).colorScheme;
    final muted = TextStyle(color: colors.onSurfaceVariant);
    final onMenu = this.onMenu;
    return Padding(
      padding: const EdgeInsets.fromLTRB(28, 4, 28, 16),
      child: Row(
        children: [
          cover,
          const SizedBox(width: 24),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: text.headlineLarge!.copyWith(fontWeight: FontWeight.w800),
                ),
                Row(
                  children: [
                    if (artist case final artist?) ...[
                      Flexible(
                        child: InkWell(
                          borderRadius: BorderRadius.circular(4),
                          onTap: onArtist,
                          child: Text(
                            artist,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(color: colors.primary, fontWeight: FontWeight.w600),
                          ),
                        ),
                      ),
                      Text(' · ', style: muted),
                    ],
                    Flexible(
                      child: Text(
                        subtitle,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: muted,
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    FilledButton.icon(
                      onPressed: onPlay,
                      icon: const Icon(Icons.play_arrow),
                      label: const Text('Play'),
                    ),
                    FilledButton.tonalIcon(
                      onPressed: onShuffle,
                      icon: const Icon(Icons.shuffle),
                      label: const Text('Shuffle'),
                    ),
                    TextButton(onPressed: onEnqueue, child: const Text('Add to queue')),
                    if (onEditTags != null)
                      TextButton(onPressed: onEditTags, child: const Text('Edit tags')),
                    if (onEditRules != null)
                      TextButton(onPressed: onEditRules, child: const Text('Edit rules')),
                    if (onMenu != null)
                      Builder(
                        builder: (context) => IconButton(
                          tooltip: 'More',
                          icon: const Icon(Icons.more_horiz),
                          onPressed: () {
                            final button = context.findRenderObject()! as RenderBox;
                            onMenu(button.localToGlobal(button.size.bottomLeft(Offset.zero)));
                          },
                        ),
                      ),
                  ],
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _PlaylistCover extends StatelessWidget {
  const _PlaylistCover({required this.smart});

  final bool smart;

  @override
  Widget build(BuildContext context) {
    return SizedBox.square(
      dimension: 172,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: SviriColors.burgundy,
          borderRadius: BorderRadius.circular(14),
        ),
        child: Icon(
          smart ? Icons.auto_awesome_outlined : Icons.queue_music,
          size: 56,
          color: SviriColors.peach,
        ),
      ),
    );
  }
}

class _Empty extends StatelessWidget {
  const _Empty({required this.model});

  final LibraryModel model;

  @override
  Widget build(BuildContext context) {
    if (!model.loaded || model.busy) return const SizedBox.shrink();
    if (model.query.isNotEmpty) return const Center(child: Text('No matches'));
    if (model.view == LibraryView.playlist) {
      return Center(
        child: Text(
          model.playlist?.smart ?? false
              ? 'No songs match the rules at the moment'
              : 'Right-click songs and choose "Add to playlist" to put them here',
        ),
      );
    }
    if (model.folders.isNotEmpty) {
      final missing = model.folders.where(model.unavailableFolders.contains);
      return Center(
        child: Text(
          missing.isNotEmpty
              ? 'Not connected: ${missing.join(', ')}'
              : model.scanStopped || model.unreadable.isNotEmpty
              ? model.message ?? ''
              : 'There is no music in your folders',
          textAlign: TextAlign.center,
        ),
      );
    }
    return Center(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        spacing: 16,
        children: [
          Text('Where is your music?', style: Theme.of(context).textTheme.titleLarge),
          const Text(
            'Choose a folder. Everything in it shows up here, and new songs are added on their own.',
          ),
          FilledButton.icon(
            onPressed: () => pickFolder(model),
            icon: const Icon(Icons.create_new_folder_outlined),
            label: const Text('Choose a folder'),
          ),
        ],
      ),
    );
  }
}

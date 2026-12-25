import 'dart:async';
import 'dart:io';
import 'dart:math';

import 'package:collection/collection.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart' show PlatformException;
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show AnyhowException, Int64List;

import 'platform.dart';
import 'rust/api/discover.dart';
import 'rust/api/library.dart';
import 'rust/api/playlists.dart';

/// What went wrong, in the words of the library or of Android, and without the stack trace.
String describeError(Object error) => switch (error) {
  AnyhowException(:final message) => message.split('\n').first,
  PlatformException(:final message?) => message,
  _ => '$error',
};

/// What the library is shown as when nothing is searched for.
enum LibraryView { songs, albums, artists, playlist, folder }

/// Why there is nothing to show after looking for songs on this phone.
enum PhoneScan { empty, refused, failed }

/// An album or an artist, with its songs in order.
class TrackGroup {
  TrackGroup.album(Album this.album)
    : artist = null,
      title = album.title,
      subtitle = [album.artist ?? 'Various artists', ?album.year].join(' · '),
      cover = album.cover,
      ids = album.trackIds;

  TrackGroup.artist(Artist this.artist)
    : album = null,
      title = artist.name,
      subtitle = [
        if (artist.albumCount > 0) _count(artist.albumCount, 'album'),
        _count(artist.trackIds.length, 'song'),
      ].join(' · '),
      cover = artist.cover,
      ids = artist.trackIds;

  final Album? album;
  final Artist? artist;
  final String title;
  final String subtitle;
  final String? cover;
  final Int64List ids;

  static String _count(int n, String what) => n == 1 ? '1 $what' : '$n ${what}s';
}

/// The list on screen: which tracks it holds, and the rows that were loaded so far.
class LibraryModel extends ChangeNotifier {
  LibraryModel(this._realLibrary, {required this.dataDir}) : _library = _realLibrary {
    unawaited(_reload());
  }

  static const _pageSize = 64;
  static const _pagesKept = 40;

  final String dataDir;
  final MusicLibrary _realLibrary;
  MusicLibrary? _testLibrary;
  MusicLibrary _library;

  Int64List _ids = Int64List(0);
  final _pages = <int, List<TrackRow>>{};
  String _query = '';
  TrackOrder _order = TrackOrder.title;
  int _reloads = 0;

  LibraryView view = LibraryView.songs;

  /// The albums or artists of [view]. Empty for songs.
  List<TrackGroup> groups = const [];

  /// The album or artist whose songs are on screen, or null.
  TrackGroup? opened;

  /// Leaves out songs that would have to be streamed from the computer. Phone only.
  bool phoneOnly = false;

  /// All playlists by name.
  List<Playlist> playlists = const [];

  /// The playlist on screen when [view] says so.
  Playlist? playlist;

  /// The folder on screen when [view] says so, as `SongFolder.path`. Desktop only.
  String folder = '';

  /// The folders right inside [folder].
  List<SongFolder> subfolders = const [];

  /// For a playlist filled by hand, the id of each place in it, parallel to [ids]. Null for every
  /// other list.
  Int64List? _items;

  /// The songs of a smart playlist in random order. Drawn once each time it is opened, so that
  /// the list does not jump around whenever something in the library changes.
  Int64List? _drawn;

  /// Text that describes a running scan, or null.
  String? status;
  String? message;

  /// How the last search for songs on this phone ended, if it found none.
  PhoneScan? phoneScan;
  bool loaded = false;

  /// There is not a single song, on this device or elsewhere.
  bool libraryEmpty = false;

  /// What [ids] belongs to. Behind [view] and [playlist] while the next list is being read.
  (LibraryView, int?) _shown = (LibraryView.songs, null);

  /// The folders on disk that make up the library. Desktop only.
  List<String> folders = const [];

  /// Those that could not be reached by the last scan, such as an unplugged drive.
  Set<String> unavailableFolders = const {};

  /// Folders and files the last scan could not read, each with the reason.
  List<String> unreadable = const [];

  /// The user stopped the last scan before it was done.
  bool scanStopped = false;

  bool _scanning = false;
  bool _scanAgain = false;

  bool get showsTestLibrary => _testLibrary != null && _library == _testLibrary;
  bool get busy => status != null;

  /// Whether [stopScan] has something to stop.
  bool get scanning => _scanning;
  String get query => _query;
  TrackOrder get order => _order;
  Int64List get ids => _ids;
  int get length => _ids.length;

  /// Whether [ids] is what [view] says, and not still the list from before.
  bool get settled => loaded && _shown == (view, playlist?.id);

  /// For what is asked of the library itself, and not of the list on screen.
  MusicLibrary get library => _realLibrary;

  /// Whether the list on screen is a playlist that can be rearranged.
  bool get arrangeable => _items != null;

  /// Identifies the rows of the list on screen, also while it changes. A song can be in a playlist
  /// twice, so there its place counts and not the song.
  List<int> get keys => (_items ?? _ids).inner;

  /// Loads the page around [index] if needed. Fast enough to call while building a row.
  TrackRow? row(int index) {
    final page = index ~/ _pageSize;
    var rows = _pages.remove(page);
    if (rows == null) {
      final start = page * _pageSize;
      rows = _library.rows(
        ids: Int64List.sublistView(_ids.inner, start, min(start + _pageSize, _ids.length)),
      );
      if (_pages.length >= _pagesKept) _pages.remove(_pages.keys.first);
    }
    _pages[page] = rows; // Last in the map is the most recently used.
    return rows.elementAtOrNull(index % _pageSize);
  }

  Future<QueueItems> queueItems(Int64List ids) => _library.queueItems(ids: ids);

  void setPhoneOnly(bool value) {
    phoneOnly = value;
    unawaited(_reload());
  }

  void setQuery(String query) {
    if (query == _query) return;
    _query = query;
    unawaited(_reload());
  }

  void setOrder(TrackOrder order) {
    _order = order;
    unawaited(_reload());
  }

  /// Leaves an open album, artist or playlist, and any search.
  void show(LibraryView view, {TrackOrder? order, Playlist? playlist, String folder = ''}) {
    this.view = view;
    this.playlist = playlist;
    this.folder = folder;
    subfolders = const [];
    if (playlist != null) _library = _realLibrary; // Test tracks have no playlists.
    _drawn = null;
    _order = order ?? _order;
    _query = '';
    opened = null;
    groups = const [];
    unawaited(_reload());
  }

  /// Shows the songs of [group], or goes back to all groups if it is null.
  void open(TrackGroup? group) {
    opened = group;
    unawaited(_reload());
  }

  /// Shows the album or artist, as [view] says, that a track belongs to.
  Future<void> openGroupOf(int trackId, LibraryView view) async {
    final group = _groupWith(await _groups(view), trackId);
    if (group == null) return;
    show(view);
    open(group);
  }

  Future<List<TrackGroup>> _groups(LibraryView view) async => switch (view) {
    LibraryView.songs || LibraryView.playlist || LibraryView.folder => const [],
    LibraryView.albums => [for (final a in await _library.albums()) TrackGroup.album(a)],
    LibraryView.artists => [for (final a in await _library.artists()) TrackGroup.artist(a)],
  };

  static TrackGroup? _groupWith(List<TrackGroup> groups, int trackId) =>
      groups.where((group) => group.ids.inner.contains(trackId)).firstOrNull;

  Future<void> loadPlaylists() async {
    playlists = await _realLibrary.playlists();
    if (playlist case final shown?) {
      playlist = playlists.where((other) => other.id == shown.id).firstOrNull;
      if (playlist == null) show(LibraryView.songs);
    }
    notifyListeners();
  }

  /// Creates a playlist, smart if there are [rules], and shows it if [open] is set.
  Future<void> createPlaylist(
    String name, {
    Int64List? tracks,
    SmartRules? rules,
    bool open = false,
  }) async {
    final id = rules == null
        ? await _realLibrary.createPlaylist(name: name, tracks: tracks ?? Int64List(0))
        : await _realLibrary.createSmartPlaylist(name: name, rules: rules);
    await loadPlaylists();
    if (open) openPlaylist(id);
  }

  void openPlaylist(int id) {
    final playlist = playlists.where((other) => other.id == id).firstOrNull;
    if (playlist != null) show(LibraryView.playlist, playlist: playlist);
  }

  Future<void> renamePlaylist(Playlist playlist, String name) async {
    await _realLibrary.renamePlaylist(playlist: playlist.id, name: name);
    await loadPlaylists();
  }

  Future<void> deletePlaylist(Playlist playlist) async {
    await _realLibrary.deletePlaylist(playlist: playlist.id);
    await loadPlaylists();
  }

  Future<void> restorePlaylist(Playlist playlist) async {
    await _realLibrary.restorePlaylist(playlist: playlist.id);
    await loadPlaylists();
  }

  Future<void> setRules(Playlist playlist, SmartRules rules) async {
    await _realLibrary.setSmartRules(playlist: playlist.id, rules: rules);
    _drawn = null;
    await _reload();
  }

  /// Returns the ids of the new places in the playlist.
  Future<Int64List> addToPlaylist(int playlist, Int64List tracks) async {
    final items = await _realLibrary.addToPlaylist(playlist: playlist, tracks: tracks);
    if (this.playlist?.id == playlist) await _reload();
    return items;
  }

  /// Takes places out of the playlist, see [keys].
  Future<void> removeItems(List<int> items) async {
    await _realLibrary.removePlaylistItems(items: Int64List.fromList(items));
    await _reload();
  }

  Future<void> restoreItems(List<int> items) async {
    await _realLibrary.restorePlaylistItems(items: Int64List.fromList(items));
    await _reload();
  }

  /// Moves places of the playlist on screen in front of the row at [index], or to the end if
  /// there is none.
  Future<void> moveItems(List<int> items, int index) async {
    final playlist = this.playlist;
    final keys = _items?.inner;
    if (playlist == null || keys == null) return;
    final before = keys.elementAtOrNull(index);

    // Shown at once. Waiting for the library would let the rows jump back for a moment.
    final moving = items.toSet();
    final rows = [for (var i = 0; i < keys.length; i++) (keys[i], _ids.inner[i])];
    bool moves((int, int) row) => moving.contains(row.$1);
    final moved = [
      ...rows.take(index).whereNot(moves),
      ...rows.where(moves),
      ...rows.skip(index).whereNot(moves),
    ];
    _items = Int64List.fromList([for (final (item, _) in moved) item]);
    _ids = Int64List.fromList([for (final (_, track) in moved) track]);
    refreshRows();

    await _realLibrary.movePlaylistItems(
      playlist: playlist.id,
      items: Int64List.fromList(items),
      before: before,
    );
    await _reload();
  }

  /// 0 stars remove the rating.
  Future<void> rate(Int64List tracks, int stars) async {
    await _realLibrary.setRating(tracks: tracks, stars: stars);
    // The song may no longer belong in a smart playlist.
    playlist?.smart ?? false ? await _reload() : refreshRows();
  }

  /// Whether the file of a track is only on the computer.
  bool isElsewhere(int track) => switch (_realRow(track)?.place) {
    TrackPlace.computer || TrackPlace.waiting => true,
    _ => false,
  };

  /// 0 when not rated. Null if the library does not have the track.
  int? ratingOf(int? track) => track == null ? null : _realRow(track)?.rating;

  TrackRow? _realRow(int track) => _realLibrary.rows(ids: Int64List.fromList([track])).firstOrNull;

  void clearMessage() {
    message = null;
    notifyListeners();
  }

  /// Shows new ratings, play counts and tags in the same list.
  void refreshRows() {
    _pages.clear();
    notifyListeners();
  }

  /// For changes that can move songs to another place, such as new tags, and for new folders.
  Future<void> reload() async {
    folders = await _realLibrary.folders();
    await _reload();
  }

  /// Looks for songs on this phone and returns how many there are. Null if that did not work, and
  /// then [message] says why.
  Future<int?> scanPhone() async {
    if (busy) return null;
    _library = _realLibrary;
    message = null;
    phoneScan = null;
    // Often it is done at once, and then nobody would see that it has looked at all.
    final seen = Future<void>.delayed(const Duration(milliseconds: 700));
    try {
      _setStatus('Looking for music on this phone');
      if (!await Platform.requestAudioPermission()) {
        phoneScan = PhoneScan.refused;
        message =
            'Sviri is not allowed to see the songs on this phone. You can change that in the '
            'Android settings for Sviri.';
        return null;
      }
      final files = await Platform.audioFiles();
      await _follow(_realLibrary.scanFiles(paths: files), 'Reading songs');
      await seen;
      if (files.isNotEmpty) return files.length;
      phoneScan = PhoneScan.empty;
      message =
          'There are no songs on this phone. Download some from your computer, or copy them into '
          'the Music folder of this phone.';
      return 0;
    } on Object catch (e) {
      phoneScan = PhoneScan.failed;
      message = 'Looking for music did not work: ${describeError(e)}';
      return null;
    } finally {
      _setStatus(null);
      await _reload();
    }
  }

  /// Reads all folders, then follows their changes. Desktop only.
  Future<void> followFolders() async {
    _realLibrary.watch().listen(
      (update) async {
        if (update.summary case final summary?) await _onSummary(summary);
        await _reload();
      },
      // The next change scans again, so there is nothing to do but say it.
      onError: (Object e) {
        message = 'Could not follow changes in your folders: $e';
        notifyListeners();
      },
    );
    folders = await _realLibrary.folders();
    await loadPlaylists();
    await _scanFolders();
  }

  Future<void> addFolder(String path) => _changeFolders(() => _realLibrary.addFolder(path: path));

  Future<void> removeFolder(String path) =>
      _changeFolders(() => _realLibrary.removeFolder(path: path));

  Future<void> _changeFolders(Future<void> Function() change) async {
    try {
      await change();
    } on Object catch (e) {
      message = 'Could not change the folders: $e';
      notifyListeners();
      return;
    }
    folders = await _realLibrary.folders();
    notifyListeners();
    await _scanFolders();
  }

  /// Reads all folders again.
  Future<void> rescan() => _scanFolders();

  /// Songs that were read so far stay in the library.
  void stopScan() {
    _scanAgain = false;
    _realLibrary.cancelScan();
  }

  Future<void> _scanFolders() async {
    if (_scanning) {
      // The running scan works from an outdated list of folders. What it has read so far is kept.
      _scanAgain = true;
      _realLibrary.cancelScan();
      return;
    }
    _scanning = true;
    scanStopped = false;
    message = null;
    try {
      do {
        _scanAgain = false;
        if (folders.isNotEmpty) _setStatus('Looking for music');
        await _follow(_realLibrary.scan(), 'Reading songs');
      } while (_scanAgain);
    } on Object catch (e) {
      message = 'The scan failed: $e';
    } finally {
      _scanning = false;
      _setStatus(null);
      await _reload();
    }
  }

  Future<void> showTestLibrary() async {
    if (busy) return;
    message = null;
    _setStatus('Creating test tracks');
    try {
      final dir = '$dataDir/test-library';
      _testLibrary ??= await MusicLibrary.open(dir: dir);
      _library = _testLibrary!;
      await _follow(_library.fillWithTestTracks(dir: dir, count: 10000), 'Creating test tracks');
    } on Object catch (e) {
      message = 'Could not create the test library: $e';
    } finally {
      _setStatus(null);
      await _reload();
    }
  }

  Future<void> showPhoneLibrary() async {
    _library = _realLibrary;
    await _reload();
  }

  Future<void> _follow(Stream<ScanUpdate> updates, String verb) async {
    final sinceReload = Stopwatch()..start();
    await for (final update in updates) {
      if (update.summary case final summary?) {
        await _onSummary(summary);
        return; // Nothing comes after it.
      }
      if (update.folder case final folder?) {
        _setStatus('Looking for music: ${update.found} found\n$folder');
      } else if (update.total > 0) {
        _setStatus('$verb: ${update.done} of ${update.total}');
      }
      if (sinceReload.elapsed > const Duration(seconds: 1)) {
        await _reload();
        // Only now, so that a slow computer does not spend all its time on this.
        sinceReload.reset();
      }
    }
  }

  Future<void> _onSummary(ScanSummary summary) async {
    unreadable = [...summary.unreadable, ...summary.failed];
    scanStopped = summary.cancelled && !_scanAgain;
    final problems = [
      if (scanStopped) 'The scan was stopped. Not all songs are here.',
      if (summary.unreadable.isNotEmpty) _couldNotBeRead(summary.unreadable.length, 'folder'),
      if (summary.failed.isNotEmpty) _couldNotBeRead(summary.failed.length, 'file'),
    ];
    message = problems.isEmpty ? null : problems.join('\n');
    unavailableFolders = summary.unavailable.toSet();
    // A USB drive can have another letter than before.
    if (Platform.isDesktop) folders = await _realLibrary.folders();
  }

  static String _couldNotBeRead(int n, String what) =>
      n == 1 ? '1 $what could not be read' : '$n ${what}s could not be read';

  void _setStatus(String? value) {
    status = value;
    notifyListeners();
  }

  Future<void> _reload() async {
    final reload = ++_reloads;
    final view = this.view;
    final shown = (view, playlist?.id);
    var groups = await _groups(view);
    // The open group may have gained, lost or renamed songs.
    final opened = switch (this.opened) {
      null => null,
      final old => old.ids.inner.map((id) => _groupWith(groups, id)).nonNulls.firstOrNull,
    };
    Int64List? items;
    Int64List ids;
    var subfolders = const <SongFolder>[];
    if (_query.trim().isNotEmpty) {
      ids = await _library.search(text: _query);
    } else if (view == LibraryView.playlist) {
      (ids, items) = await _playlistRows();
    } else if (view == LibraryView.folder) {
      final inside = await _library.songsInFolder(onComputer: false, path: folder);
      (ids, subfolders) = (inside.trackIds, inside.folders);
    } else {
      ids = opened?.ids ?? await _library.trackIds(order: _order);
    }
    if (phoneOnly) {
      final offline = await _library.playableOffline(ids: ids);
      if (items != null) {
        // The places in a playlist have to stay next to their songs.
        final here = offline.inner.toSet();
        final (places, songs) = (items.inner, ids.inner);
        items = Int64List.fromList([
          for (var i = 0; i < songs.length; i++)
            if (here.contains(songs[i])) places[i],
        ]);
      }
      ids = offline;
      if (groups.isNotEmpty) {
        final here = offline.inner.toSet();
        groups = [
          for (final group in groups)
            if (group.ids.inner.any(here.contains)) group,
        ];
      }
    }
    final empty = ids.isEmpty && (await _library.trackIds(order: _order)).isEmpty;
    // A slower, older search must not replace the result of a newer one.
    if (reload != _reloads) return;
    this.groups = groups;
    this.opened = opened;
    this.subfolders = subfolders;
    _ids = ids;
    _items = items;
    _pages.clear();
    _shown = shown;
    libraryEmpty = empty;
    loaded = true;
    notifyListeners();
  }

  /// The songs of the playlist on screen, with their places if it is filled by hand.
  Future<(Int64List, Int64List?)> _playlistRows() async {
    final playlist = this.playlist;
    if (playlist == null) return (Int64List(0), null);
    try {
      if (!playlist.smart) {
        final items = await _realLibrary.playlistItems(playlist: playlist.id);
        return (items.trackIds, items.itemIds);
      }
      if (_drawn case final drawn?) return (drawn, null);
      final rules = await _realLibrary.smartRules(playlist: playlist.id);
      final ids = await _realLibrary.playlistTracks(playlist: playlist.id);
      if (rules?.sort == SmartSort.random && this.playlist == playlist) _drawn = ids;
      return (ids, null);
    } on Object catch (e) {
      message = 'Could not open ${playlist.name}: ${describeError(e)}';
      return (Int64List(0), null);
    }
  }

  Future<void> deleteTestLibrary() async {
    if (busy) return;
    final library = _testLibrary;
    _testLibrary = null;
    _library = _realLibrary;
    await _reload();
    library?.dispose();
    final dir = Directory('$dataDir/test-library');
    if (dir.existsSync()) await dir.delete(recursive: true);
  }
}

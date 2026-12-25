import 'dart:async';
import 'dart:io' show File;

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import 'feedback.dart';
import 'library_model.dart';
import 'now_playing_page.dart';
import 'phone_link.dart';
import 'phone_player.dart';
import 'platform.dart';
import 'player_bar.dart';
import 'playlist_actions.dart';
import 'playlists_view.dart';
import 'rust/api/library.dart';
import 'rust/api/playlists.dart';
import 'scroll_test.dart';
import 'search_field.dart';
import 'selection_bar.dart';
import 'settings.dart';
import 'settings/phone_settings.dart';
import 'settings/settings_page.dart';
import 'song_selection.dart';
import 'sync_page.dart';
import 'tag_editor.dart';
import 'track_list.dart';
import 'track_sheet.dart';

class HomePage extends StatefulWidget {
  const HomePage({
    super.key,
    required this.model,
    required this.player,
    required this.link,
    required this.settings,
  });

  final LibraryModel model;
  final PhonePlayer player;
  final PhoneLink link;
  final Settings settings;

  @override
  State<HomePage> createState() => _HomePageState();
}

enum _Tab { songs, playlists }

class _HomePageState extends State<HomePage> {
  final _scroll = ScrollController();

  /// For lists that can be rearranged. They are another widget, which cannot share a controller.
  final _arrangeScroll = ScrollController();
  final _search = TextEditingController();
  final _selection = SongSelection();
  _Tab _tab = _Tab.songs;
  late final StreamSubscription<String> _notices;

  LibraryModel get model => widget.model;

  /// Whether the list on screen is a playlist, and not the songs or all playlists.
  bool get _inPlaylist => _tab == _Tab.playlists && model.playlist != null;

  @override
  void initState() {
    super.initState();
    _notices = widget.player.notices.listen(_showNotice);
    unawaited(model.loadPlaylists());
    unawaited(_finishScan());
    unawaited(_finishEdits());
    model.addListener(_onModel);
  }

  @override
  void dispose() {
    unawaited(_notices.cancel());
    model.removeListener(_onModel);
    _scroll.dispose();
    _arrangeScroll.dispose();
    _search.dispose();
    _selection.dispose();
    super.dispose();
  }

  void _showNotice(String text) => ScaffoldMessenger.of(context)
    ..hideCurrentSnackBar()
    ..showSnackBar(SnackBar(content: Text(text)));

  void _openSync({String? code}) => Navigator.push(
    context,
    MaterialPageRoute<void>(
      builder: (_) => SyncPage(link: widget.link, player: widget.player, code: code),
    ),
  );

  Future<void> _finishScan() async {
    final code = await Platform.missedCode();
    if (code != null && mounted) _openSync(code: code);
  }

  /// Repairs songs whose edit was cut short because the app was closed or the phone died.
  Future<void> _finishEdits() async {
    final library = model.library;
    final songs = await library.queueItems(ids: await library.interruptedEdits());
    final broken = [
      for (final (i, id) in songs.ids.inner.indexed)
        // It may be on a memory card that is not there now.
        if (await File(songs.paths[i]).exists()) (id, songs.titles[i]),
    ];
    if (broken.isEmpty || !mounted) return;
    final repair = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Repair your music?'),
        content: Text(
          'The app was stopped while it saved the tags of '
          '${broken.map((song) => song.$2).join(', ')}. This can stop the music from playing. '
          'There is a backup from before the edit.',
        ),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context, false), child: const Text('Not now')),
          FilledButton(onPressed: () => Navigator.pop(context, true), child: const Text('Repair')),
        ],
      ),
    );
    if (!(repair ?? false) || !mounted) return;
    await attempt(context, 'repair the music', () async {
      final tracks = Int64List.fromList([for (final (id, _) in broken) id]);
      if (!await widget.player.prepareEdits(tracks)) return;
      try {
        for (final (id, _) in broken) {
          await widget.player.here.repair(id);
        }
      } finally {
        await widget.player.finishEdits(tracks);
        await model.reload();
      }
      if (mounted) notify(context, 'Your music is repaired');
    });
  }

  /// Songs that are on the computer too, or only there, are edited there.
  Future<void> _editTags(Int64List tracks) => attempt(context, 'edit the tags', () async {
    final here = await model.library.editableHere(tracks: tracks);
    if (!mounted) return;
    final others = tracks.length - here.length;
    if (others > 0) {
      notify(context, 'Left out ${countSongs(others)}. Edit what is on your computer there.');
    }
    if (here.isNotEmpty) await editTags(context, model, widget.player, here);
  });

  Playlist? _shown;

  void _onModel() {
    if (model.playlist?.id == _shown?.id) return;
    // A new playlist opens on its own, and the open one can be deleted.
    if (model.playlist != null) _tab = _Tab.playlists;
    _listChanged();
  }

  void _listChanged() {
    _shown = model.playlist;
    _selection.end();
    _search.clear();
    _toTop();
  }

  void _toTop() {
    for (final scroll in [_scroll, _arrangeScroll]) {
      if (scroll.hasClients) scroll.jumpTo(0);
    }
  }

  void _show(_Tab tab) {
    if (model.playlist != null) model.show(LibraryView.songs);
    if (tab != _tab || _shown != null) _listChanged();
    setState(() => _tab = tab);
  }

  /// Lets the user pick songs from the whole library for the playlist on screen.
  void _pickSongsFor(Playlist playlist) {
    _show(_Tab.songs);
    _selection.start(target: playlist);
  }

  void _endSelection() {
    final target = _selection.target;
    _selection.end();
    if (target != null) model.openPlaylist(target.id);
  }

  Future<void> _addSelection() async {
    final target = _selection.target;
    final tracks = _selection.tracks(model);
    if (target == null) {
      await addToPlaylist(context, model, tracks);
      _selection.end();
    } else {
      await addToChosenPlaylist(context, model, target, tracks);
      _endSelection();
    }
  }

  Future<void> _rate(Int64List tracks, int stars) =>
      attempt(context, 'save the rating', () => model.rate(tracks, stars));

  void _onTap(int index) {
    if (_selection.active) {
      _selection.toggle(model.keys[index]);
    } else {
      widget.player.playFrom(model, index);
    }
  }

  void _showTrack(int index) {
    final track = model.row(index);
    if (track == null) return;
    final key = model.keys[index];
    final id = Int64List.fromList([track.id]);
    showTrackSheet(
      context,
      track: track,
      onRate: (stars) => _rate(id, stars),
      actions: [
        if (widget.player.playsOnComputer) ...[
          (
            icon: Icons.playlist_play,
            title: 'Play next on my computer',
            run: () => widget.player.playNextOnComputer(id),
          ),
          (
            icon: Icons.queue_music,
            title: 'Add to the queue on my computer',
            run: () => widget.player.enqueueOnComputer(id),
          ),
        ],
        (
          icon: Icons.playlist_add,
          title: 'Add to playlist',
          run: () => addToPlaylist(context, model, id),
        ),
        if (track.place == TrackPlace.here)
          (icon: Icons.edit_outlined, title: 'Edit tags', run: () => _editTags(id)),
        if (model.arrangeable)
          (
            icon: Icons.playlist_remove,
            title: 'Remove from this playlist',
            run: () => removeFromPlaylist(context, model, [key]),
          ),
        (
          icon: Icons.checklist,
          title: 'Select several songs',
          run: () => _selection.start(key: key),
        ),
        ..._transferActions(track),
      ],
    );
  }

  /// Moves one song, or the whole list on screen, between this phone and the computer.
  List<SheetAction> _transferActions(TrackRow track) {
    final link = widget.link;
    final (one, all) = (Int64List.fromList([track.id]), model.ids);
    SheetAction action(IconData icon, String title, Future<void> Function() run) =>
        (icon: icon, title: title, run: () => orShowError(context, run));
    return [
      ...switch (track.place) {
        TrackPlace.here => [
          if (link.paired)
            action(Icons.upload, 'Copy to my computer', () => link.copyToComputer(one)),
        ],
        TrackPlace.copying => [
          action(Icons.close, 'Do not copy to my computer', () => link.doNotCopy(one)),
        ],
        TrackPlace.both => const [],
        TrackPlace.computer => [action(Icons.download, 'Download', () => link.download(one))],
        TrackPlace.waiting => [
          action(Icons.close, 'Do not download', () => link.removeDownloads(one)),
        ],
        TrackPlace.downloaded => [
          action(Icons.delete_outline, 'Remove from this phone', () => link.removeDownloads(one)),
        ],
      },
      if (link.paired && all.length > 1)
        action(
          Icons.download_for_offline_outlined,
          'Download all ${all.length} songs in this list',
          () => link.download(all),
        ),
    ];
  }

  /// Starts [transfer] for the picked songs. It leaves out those that are there already.
  Future<void> _transfer(Future<void> Function(Int64List) transfer) async {
    await orShowError(context, () => transfer(_selection.tracks(model)));
    _selection.end();
  }

  void _back() {
    if (_selection.active) {
      _endSelection();
    } else {
      _show(_inPlaylist ? _Tab.playlists : _Tab.songs);
    }
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([model, _selection]),
    builder: (context, _) => PopScope(
      canPop: _tab == _Tab.songs && !_selection.active,
      onPopInvokedWithResult: (popped, _) {
        if (!popped) _back();
      },
      child: Scaffold(
        appBar: _tab == _Tab.songs ? _songsBar() : _playlistsBar(),
        body: Column(
          children: [
            _StatusLine(model: model),
            if (_selection.active)
              SelectionBar(
                selection: _selection,
                onCancel: _endSelection,
                onAdd: _addSelection,
                onSelectAll: () => _selection.addAll(model.keys),
                onRate: (stars) async {
                  await _rate(_selection.tracks(model), stars);
                  _selection.end();
                },
                onEdit: () async {
                  await _editTags(_selection.tracks(model));
                  _selection.end();
                },
                onRemove: model.arrangeable
                    ? () async {
                        await removeFromPlaylist(context, model, _selection.keys);
                        _selection.end();
                      }
                    : null,
                onCopy: widget.link.paired ? () => _transfer(widget.link.copyToComputer) : null,
                onDownload: widget.link.paired ? () => _transfer(widget.link.download) : null,
              )
            else if (_inPlaylist)
              PlaylistHeader(
                model: model,
                onPlay: () => widget.player.playAll(model),
                onAdd: () => _pickSongsFor(model.playlist!),
              ),
            Expanded(child: _content()),
          ],
        ),
        bottomNavigationBar: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            MediaQuery.removePadding(
              context: context,
              removeBottom: true,
              child: PlayerBar(player: widget.player, onOpen: _openPlayer),
            ),
            NavigationBar(
              selectedIndex: _tab.index,
              onDestinationSelected: (index) => _show(_Tab.values[index]),
              destinations: const [
                NavigationDestination(icon: Icon(Icons.music_note), label: 'Songs'),
                NavigationDestination(icon: Icon(Icons.queue_music), label: 'Playlists'),
              ],
            ),
          ],
        ),
      ),
    ),
  );

  void _openPlayer() => Navigator.push(
    context,
    MaterialPageRoute<void>(
      builder: (_) => NowPlayingPage(model: model, player: widget.player),
    ),
  );

  Widget _content() {
    if (_tab == _Tab.playlists && !_inPlaylist) {
      return PlaylistsView(model: model, onOpen: (playlist) => model.openPlaylist(playlist.id));
    }
    if (model.length == 0) return _Empty(model: model, onConnect: _openSync);
    return TrackList(
      model: model,
      controller: model.arrangeable ? _arrangeScroll : _scroll,
      onTap: _onTap,
      onLongPress: model.showsTestLibrary || _selection.active ? null : _showTrack,
      onMove: model.arrangeable
          ? (index, to) =>
                attempt(context, 'move it', () => model.moveItems([model.keys[index]], to))
          : null,
      isSelected: _selection.active ? (index) => _selection.contains(model.keys[index]) : null,
    );
  }

  PreferredSizeWidget _playlistsBar() {
    final playlist = model.playlist;
    if (playlist == null) {
      return AppBar(
        title: const Text('Playlists'),
        actions: [NewPlaylistMenu(model: model)],
      );
    }
    return AppBar(
      leading: BackButton(onPressed: _back),
      title: Text(playlist.name),
      actions: [PlaylistMenu(model: model, playlist: playlist)],
    );
  }

  PreferredSizeWidget _songsBar() => AppBar(
    titleSpacing: 16,
    title: SearchField(
      controller: _search,
      onChanged: (text) {
        model.setQuery(text);
        _toTop();
      },
    ),
    actions: [
      ListenableBuilder(
        listenable: widget.link,
        builder: (_, _) => IconButton(
          tooltip: 'My computer',
          icon: Icon(widget.link.state?.download == null ? Icons.computer : Icons.downloading),
          onPressed: _openSync,
        ),
      ),
      PopupMenuButton<TrackOrder>(
        tooltip: 'Sort',
        icon: const Icon(Icons.sort),
        initialValue: model.order,
        onSelected: (order) {
          model.setOrder(order);
          _toTop();
        },
        itemBuilder: (_) => [
          const PopupMenuItem(value: TrackOrder.title, child: Text('Title')),
          const PopupMenuItem(value: TrackOrder.artist, child: Text('Artist')),
          const PopupMenuItem(value: TrackOrder.album, child: Text('Album')),
          const PopupMenuItem(value: TrackOrder.recentlyAdded, child: Text('Recently added')),
          if (widget.link.paired || model.phoneOnly) ...[
            const PopupMenuDivider(),
            CheckedPopupMenuItem(
              checked: model.phoneOnly,
              onTap: () {
                model.setPhoneOnly(!model.phoneOnly);
                _toTop();
              },
              child: const Text('Only on this phone'),
            ),
          ],
        ],
      ),
      IconButton(
        tooltip: 'Settings',
        icon: const Icon(Icons.settings_outlined),
        onPressed: () => SettingsPage.show(
          context,
          phoneSettings(
            settings: widget.settings,
            model: model,
            player: widget.player,
            link: widget.link,
            onScrollTest: _scrollTest,
          ),
        ),
      ),
    ],
  );

  Future<void> _scrollTest() async {
    Navigator.popUntil(context, (route) => route.isFirst);
    _show(_Tab.songs);
    _search.clear();
    model.setQuery('');
    await model.showTestLibrary();
    // The list must be on screen before it can scroll.
    await WidgetsBinding.instance.endOfFrame;
    if (!mounted || !_scroll.hasClients) return;
    final refreshRate = View.of(context).display.refreshRate;
    final result = await runScrollTest(_scroll, refreshRate);
    if (!mounted) return;
    await showDialog<void>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(result.passed ? 'Scrolling is smooth' : 'Scrolling is not smooth enough'),
        content: Text(
          'Missed frames: ${result.missed} of ${result.frames + result.missed} '
          '(${result.missedPercent.toStringAsFixed(2)}%, target under 1%)\n'
          'Longest gap: ${result.slowestMs.toStringAsFixed(1)} ms\n'
          'Screen: ${result.refreshRate.toStringAsFixed(0)} Hz',
        ),
        actions: [TextButton(onPressed: () => Navigator.pop(context), child: const Text('Close'))],
      ),
    );
  }
}

class _StatusLine extends StatelessWidget {
  const _StatusLine({required this.model});

  final LibraryModel model;

  @override
  Widget build(BuildContext context) {
    final text = model.status ?? model.message;
    if (text == null) return const SizedBox.shrink();
    return Column(
      children: [
        if (model.busy) const LinearProgressIndicator(),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
          child: Align(alignment: Alignment.centerLeft, child: Text(text)),
        ),
      ],
    );
  }
}

class _Empty extends StatelessWidget {
  const _Empty({required this.model, required this.onConnect});

  final LibraryModel model;
  final VoidCallback onConnect;

  @override
  Widget build(BuildContext context) {
    if (!model.loaded || model.busy) return const SizedBox.shrink();
    if (model.query.isNotEmpty) return const Center(child: Text('No matches'));
    if (model.playlist case final playlist?) {
      final text = model.phoneOnly
          ? 'No songs of this playlist are on this phone'
          : playlist.smart
          ? 'No songs match the rules now'
          : 'This playlist is empty';
      return Center(child: Text(text));
    }
    if (model.phoneOnly) return const Center(child: Text('No songs on this phone'));
    return Center(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        spacing: 12,
        children: [
          const Text('No music yet'),
          FilledButton(onPressed: model.scanPhone, child: const Text('Find music on this phone')),
          FilledButton.tonal(onPressed: onConnect, child: const Text('Connect my computer')),
          TextButton(onPressed: model.showTestLibrary, child: const Text('Use 10,000 test tracks')),
        ],
      ),
    );
  }
}

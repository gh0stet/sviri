import 'dart:async';

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../feedback.dart';
import '../library_model.dart';
import '../now_playing_page.dart';
import '../phone_link.dart';
import '../phone_player.dart';
import '../playlist_actions.dart';
import '../rust/api/library.dart';
import '../rust/api/playlists.dart';
import '../rust/api/sync.dart' show ComputerLink;
import '../settings.dart';
import '../settings/phone_settings.dart';
import '../song_selection.dart';
import '../sync_page.dart';
import '../tag_editor.dart';
import '../track_sheet.dart';
import 'phone_page.dart';
import 'search_page.dart';
import 'songs_page.dart';

enum PhoneTab {
  home('Home', Icons.home_outlined),
  library('Library', Icons.music_note_outlined),
  folders('Folders', Icons.folder_outlined),
  playlists('Playlists', Icons.queue_music);

  const PhoneTab(this.label, this.icon);

  final String label;
  final IconData icon;
}

/// What the rows of all lists show about the player. Changes much less often than the player.
class NowPlaying extends ChangeNotifier {
  NowPlaying(this._player) {
    _player.addListener(_update);
    _update();
  }

  final PhonePlayer _player;
  int? trackId;

  /// Songs that are only on the computer can be played.
  bool computerThere = false;

  void _update() {
    final next = (_player.trackId, _player.computerLink == ComputerLink.connected);
    if (next == (trackId, computerThere)) return;
    trackId = next.$1;
    computerThere = next.$2;
    notifyListeners();
  }

  @override
  void dispose() {
    _player.removeListener(_update);
    super.dispose();
  }
}

/// What all screens of the phone app share, and the ways between them.
class PhoneApp {
  PhoneApp({
    required this.model,
    required this.player,
    required this.link,
    required this.settings,
    required this.onScrollTest,
  }) : nowPlaying = NowPlaying(player);

  /// Only below a [PhoneScope].
  static PhoneApp of(BuildContext context) =>
      context.getInheritedWidgetOfExactType<PhoneScope>()!.app;

  final LibraryModel model;
  final PhonePlayer player;
  final PhoneLink link;
  final Settings settings;
  final Future<void> Function() onScrollTest;

  /// Below what is over the tabs, and there for as long as the app. For dialogs and messages.
  late BuildContext context;

  final NowPlaying nowPlaying;
  final selection = SongSelection();

  /// The search page is open.
  bool searching = false;

  /// The tab on screen. Each has pages of its own, which stay open while another tab is shown.
  final tab = ValueNotifier(PhoneTab.home);
  final navigators = {for (final tab in PhoneTab.values) tab: GlobalKey<NavigatorState>()};

  MusicLibrary get library => model.library;

  void dispose() {
    nowPlaying.dispose();
    selection.dispose();
    tab.dispose();
  }

  void showTab(PhoneTab next) {
    if (selection.active && selection.target == null) selection.end();
    if (next == tab.value) {
      // A second tap leads back to the start of the tab.
      navigators[next]!.currentState?.popUntil((route) => route.isFirst);
      if (next == PhoneTab.playlists && model.playlist != null) model.show(LibraryView.songs);
      return;
    }
    tab.value = next;
  }

  /// Opens a page in the tab on screen.
  Future<void> openPage(Widget page) async {
    if (selection.active && selection.target == null) selection.end();
    await navigators[tab.value]!.currentState!.push(MaterialPageRoute<void>(builder: (_) => page));
  }

  /// Opens a page over everything, also the player.
  Future<void> _openOver(Widget page) => Navigator.of(context, rootNavigator: true).push(
    MaterialPageRoute<void>(
      builder: (_) => PhoneScope(app: this, child: page),
    ),
  );

  void openSearch() => unawaited(
    navigators[tab.value]!.currentState!.push(
      MaterialPageRoute<void>(builder: (_) => const SearchPage()),
    ),
  );

  void openSettings() => unawaited(
    _openOver(
      PhonePage(
        title: 'Settings',
        children: phoneSettings(
          settings: settings,
          model: model,
          player: player,
          link: link,
          onSync: openSync,
          onFindMusic: findMusic,
          onScrollTest: onScrollTest,
        ),
      ),
    ),
  );

  /// Looks for songs on this phone. If there are none, the library says so.
  Future<void> findMusic() async {
    final found = await model.scanPhone();
    if (found == null || found == 0 || !context.mounted) return;
    notify(context, 'Found ${countSongs(found)} on this phone');
  }

  void openSync({String? code}) => unawaited(_openOver(SyncPage(link: link, code: code)));

  void openPlayer() => unawaited(
    Navigator.of(context, rootNavigator: true).push(
      PageRouteBuilder<void>(
        settings: const RouteSettings(name: 'player'),
        pageBuilder: (_, _, _) => PhoneScope(
          app: this,
          child: NowPlayingPage(model: model, player: player),
        ),
        transitionsBuilder: (_, animation, _, child) => SlideTransition(
          position: Tween(
            begin: const Offset(0, 1),
            end: Offset.zero,
          ).animate(CurvedAnimation(parent: animation, curve: Curves.easeOutCubic)),
          child: child,
        ),
      ),
    ),
  );

  /// Closes the player and what else is over the tabs, for a page that opens in one of them.
  void _closeAll() => Navigator.of(context, rootNavigator: true).popUntil((route) => route.isFirst);

  Future<void> openAlbumOf(int track) async {
    final album = await albumWith(library, track);
    if (!context.mounted) return;
    if (album == null) return notify(context, 'This song does not name an album');
    _closeAll();
    unawaited(openPage(AlbumPage(album: album)));
  }

  Future<void> openArtistOf(int track) async {
    final artist = await artistWith(library, track);
    if (!context.mounted) return;
    if (artist == null) return notify(context, 'This song does not name an artist');
    _closeAll();
    unawaited(openPage(ArtistPage(artist: artist)));
  }

  Future<void> openFolderOf(int track) async {
    final folder = await library.folderOf(track: track);
    if (!context.mounted) return;
    if (folder == null) return notify(context, 'The folder of this song is not known');
    _closeAll();
    unawaited(openPage(FolderPage(folder: folder)));
  }

  /// Lets the user pick songs from the whole library for a playlist.
  void pickSongsFor(Playlist playlist) {
    selection.start(target: playlist);
    tab.value = PhoneTab.library;
    model.show(LibraryView.songs);
    navigators[PhoneTab.library]!.currentState?.popUntil((route) => route.isFirst);
  }

  void endSelection() {
    final target = selection.target;
    selection.end();
    if (target == null) return;
    for (final navigator in navigators.values) {
      navigator.currentState?.popUntil((route) => route.isFirst);
    }
    tab.value = PhoneTab.playlists;
    model.openPlaylist(target.id);
  }

  Future<void> addSelection() async {
    final target = selection.target;
    final tracks = selection.tracks(model);
    if (target == null) {
      await addToPlaylist(context, model, tracks);
      selection.end();
    } else {
      await addToChosenPlaylist(context, model, target, tracks);
      endSelection();
    }
  }

  Future<void> rate(Int64List tracks, int stars) =>
      attempt(context, 'save the rating', () => model.rate(tracks, stars));

  /// Songs that are on the computer too, or only there, are edited there.
  Future<void> editTagsOf(Int64List tracks) => attempt(context, 'edit the tags', () async {
    final here = await library.editableHere(tracks: tracks);
    if (!context.mounted) return;
    final others = tracks.length - here.length;
    if (others > 0) {
      notify(context, 'Left out ${countSongs(others)}. Edit what is on your computer there.');
    }
    if (here.isNotEmpty) await editTags(context, model, player, here);
  });

  Future<void> addToQueue(Int64List tracks, {required bool next}) async {
    if (!await player.addToQueue(tracks, next: next) || !context.mounted) return;
    final where = player.playsOnComputer ? ' on ${player.computerName}' : '';
    final what = tracks.length == 1 ? '' : '${countSongs(tracks.length)} ';
    notify(context, next ? 'Plays ${what}next$where' : 'Added ${what}to the queue$where');
  }

  /// Downloads those that are not on this phone.
  Future<void> download(Int64List tracks) => orShowError(context, () async {
    await link.download(tracks);
    if (context.mounted) notify(context, 'Downloading what is not on this phone yet');
  });

  /// The rating of a song and everything that can be done with it. [place] is its place in the
  /// playlist on screen. [inPlayer] says that no list with the song is on screen.
  Future<void> showSong(
    TrackRow track, {
    int? place,
    VoidCallback? onRemoveFromQueue,
    bool inPlayer = false,
  }) {
    final id = Int64List.fromList([track.id]);
    SheetAction action(IconData icon, String title, void Function() run) =>
        (icon: icon, title: title, run: run);
    SheetAction transfer(IconData icon, String title, Future<void> Function() run) =>
        action(icon, title, () => orShowError(context, run));
    return showTrackSheet(
      context,
      track: track,
      onRate: (stars) => rate(id, stars),
      note: player.playsOnComputer ? 'These play on ${player.computerName}.' : null,
      buttons: [
        action(Icons.playlist_play, 'Play next', () => addToQueue(id, next: true)),
        action(Icons.queue_music, 'Add to queue', () => addToQueue(id, next: false)),
      ],
      actions: [
        action(Icons.auto_awesome_outlined, 'Start a mix', () => player.startMix(track)),
        if (onRemoveFromQueue != null)
          action(Icons.close, 'Remove from the queue', onRemoveFromQueue),
        action(Icons.playlist_add, 'Add to playlist', () => addToPlaylist(context, model, id)),
        if (place != null)
          action(
            Icons.playlist_remove,
            'Remove from this playlist',
            () => removeFromPlaylist(context, model, [place]),
          ),
        ...switch (track.place) {
          TrackPlace.here => [
            if (link.paired)
              transfer(Icons.upload_rounded, 'Copy to my computer', () => link.copyToComputer(id)),
          ],
          TrackPlace.copying => [
            transfer(Icons.close, 'Do not copy to my computer', () => link.doNotCopy(id)),
          ],
          TrackPlace.both => const <SheetAction>[],
          TrackPlace.computer => [
            transfer(Icons.download_rounded, 'Download to this phone', () => link.download(id)),
          ],
          TrackPlace.waiting => [
            transfer(Icons.close, 'Do not download', () => link.removeDownloads(id)),
          ],
          TrackPlace.downloaded => [
            transfer(
              Icons.delete_outline,
              'Remove from this phone',
              () => link.removeDownloads(id),
            ),
          ],
        },
        if (track.album.isNotEmpty)
          action(Icons.album_outlined, 'Go to album', () => openAlbumOf(track.id)),
        if (track.artist.isNotEmpty)
          action(Icons.person_outline, 'Go to artist', () => openArtistOf(track.id)),
        action(Icons.folder_outlined, 'Show in folder', () => openFolderOf(track.id)),
        if (track.place == TrackPlace.here)
          action(Icons.edit_outlined, 'Edit tags', () => editTagsOf(id)),
        if (!inPlayer)
          action(
            Icons.check,
            'Select several',
            () => selection.start(key: place ?? track.id, inPlaylist: place != null),
          ),
      ],
    );
  }
}

/// Gives a [PhoneApp] to everything below.
class PhoneScope extends InheritedWidget {
  const PhoneScope({super.key, required this.app, required super.child});

  final PhoneApp app;

  @override
  bool updateShouldNotify(PhoneScope old) => app != old.app;
}

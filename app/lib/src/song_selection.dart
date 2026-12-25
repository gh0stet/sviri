import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import 'library_model.dart';
import 'rust/api/playlists.dart';

/// Songs that were picked by touch. They stay picked while the list is searched or sorted.
class SongSelection extends ChangeNotifier {
  /// See [LibraryModel.keys].
  final _keys = <int>{};
  bool _active = false;

  /// Where the songs go, if they are picked for one playlist.
  Playlist? target;

  /// The keys are places in the open playlist, and not songs.
  bool inPlaylist = false;

  bool get active => _active;
  int get length => _keys.length;
  bool contains(int key) => _keys.contains(key);

  /// The places of the songs in the playlist on screen, if they were picked there.
  List<int> get keys => [..._keys];

  void start({int? key, Playlist? target, bool inPlaylist = false}) {
    _keys.clear();
    if (key != null) _keys.add(key);
    this.target = target;
    this.inPlaylist = inPlaylist;
    _active = true;
    notifyListeners();
  }

  void toggle(int key) {
    if (!_keys.remove(key)) _keys.add(key);
    notifyListeners();
  }

  void addAll(Iterable<int> keys) {
    _keys.addAll(keys);
    notifyListeners();
  }

  void end() {
    if (!_active) return;
    _keys.clear();
    target = null;
    _active = false;
    notifyListeners();
  }

  /// The tracks behind the picked rows of [model]. In a playlist they are in its order, elsewhere
  /// in the order they were picked.
  Int64List tracks(LibraryModel model) {
    if (!inPlaylist || !model.arrangeable) return Int64List.fromList(keys);
    final (rows, ids) = (model.keys, model.ids.inner);
    return Int64List.fromList([
      for (var i = 0; i < rows.length; i++)
        if (_keys.contains(rows[i])) ids[i],
    ]);
  }
}

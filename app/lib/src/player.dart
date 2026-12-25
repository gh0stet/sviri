import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import 'library_model.dart';
import 'rust/api/player.dart' show Levelling;
import 'rust/api/tags.dart';
import 'settings.dart';

/// The Windows runner reads this one from the file too, before Dart has started.
const levellingSetting = Setting('levelling', Levelling.track, Levelling.values);

/// What the UI needs from a player. Phones play through the system, desktops through libmpv.
abstract class Player extends ChangeNotifier {
  /// Shows as the pause button. Stays true while the next track loads.
  bool get playing;

  /// The current track in the library, or null if it is not from there.
  int? get trackId;
  String? get title;
  String? get artist;
  String? get cover;
  String? get error;
  Duration get duration;
  Duration get position;

  /// Goes up when a play was counted or tags were edited, which lists of songs may want to show.
  int get trackChanges;

  Levelling get levelling;
  void setLevelling(Levelling value);

  bool get hasTrack => title != null;

  /// Plays the list on screen from [index].
  Future<void> playFrom(LibraryModel model, int index);
  Future<void> toggle();
  Future<void> next();
  Future<void> previous();
  Future<void> seek(Duration to);

  /// Asks for what the system wants before [tracks] are edited. Returns false if the user refused.
  Future<bool> prepareEdits(Int64List tracks) async => true;

  /// Writes tags into the file of a track. If this fails, the song is as it was, unless it is in
  /// [MusicLibrary.interruptedEdits] afterwards.
  ///
  /// Here and not in the library, because the player may have the song open.
  Future<void> editTags(int track, TagChanges changes);

  /// Call this after the last of [tracks] was edited, also if that failed.
  Future<void> finishEdits(Int64List tracks) async {}
}

import 'package:flutter/foundation.dart';

import 'library_model.dart';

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

  bool get hasTrack => title != null;

  /// Plays the list on screen from [index].
  Future<void> playFrom(LibraryModel model, int index);
  Future<void> toggle();
  Future<void> next();
  Future<void> previous();
  Future<void> seek(Duration to);
}

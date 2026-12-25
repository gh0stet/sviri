import 'dart:async';
import 'dart:convert';
import 'dart:io';

import '../rust/api/player.dart';

/// What the app remembers between runs, apart from the library.
class Settings {
  Settings._(this._file);

  double volume = 100;
  bool shuffle = false;
  PlayerRepeat repeat = PlayerRepeat.off;
  bool shareWithPhones = false;
  bool checkForUpdates = false;

  /// For songs from phones. Null as long as the user has not picked one.
  String? phoneFolder;

  final File _file;
  Timer? _save;

  static Settings load(String dataDir) {
    final settings = Settings._(File('$dataDir/settings.json'));
    try {
      if (jsonDecode(settings._file.readAsStringSync()) case final Map<String, Object?> json) {
        if (json['volume'] case final num volume) settings.volume = volume.toDouble();
        if (json['shuffle'] case final bool shuffle) settings.shuffle = shuffle;
        if (json['shareWithPhones'] case final bool share) settings.shareWithPhones = share;
        if (json['checkForUpdates'] case final bool check) settings.checkForUpdates = check;
        if (json['phoneFolder'] case final String folder) settings.phoneFolder = folder;
        settings.repeat = PlayerRepeat.values.asNameMap()[json['repeat']] ?? settings.repeat;
      }
    } on FileSystemException {
      // The first run.
    } on FormatException {
      // Damaged. Nothing in it is worth more than starting over.
    }
    return settings;
  }

  /// Saves soon, so that dragging the volume does not write on every step.
  void save() {
    _save?.cancel();
    _save = Timer(const Duration(milliseconds: 300), () {
      final json = {
        'volume': volume,
        'shuffle': shuffle,
        'repeat': repeat.name,
        'shareWithPhones': shareWithPhones,
        'checkForUpdates': checkForUpdates,
        'phoneFolder': phoneFolder,
      };
      try {
        _file.writeAsStringSync(jsonEncode(json));
      } on FileSystemException {
        // A full disk costs the volume setting, not the music.
      }
    });
  }
}

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

/// Something the app remembers on this device. Declared next to the code that uses it:
///
///     const shuffle = Setting('shuffle', false);
///     const repeat = Setting('repeat', PlayerRepeat.off, PlayerRepeat.values);
///
/// Holds a bool, a number, a text, or one of [choices].
class Setting<T extends Object> {
  const Setting(this.name, this.standard, [this.choices]);

  /// Has to stay the same, because it is what the file knows the setting by.
  final String name;

  /// Used until the user chooses something else.
  final T standard;
  final List<T>? choices;

  T _read(Object? json) => switch (choices) {
    final choices? =>
      choices.where((choice) => (choice as Enum).name == json).firstOrNull ?? standard,
    // JSON does not tell 100 from 100.0.
    null when json is num && standard is double => json.toDouble() as T,
    null => json is T ? json : standard,
  };

  Object _write(T value) => value is Enum ? value.name : value;
}

/// What the app remembers between runs, apart from the library. Tells its listeners when anything
/// changes.
class Settings extends ChangeNotifier {
  Settings._(this._file);

  final File _file;

  /// Everything in the file, also what this version does not know.
  Map<String, Object?> _values = {};
  Timer? _save;

  static Settings load(String dataDir) {
    final settings = Settings._(File('$dataDir/settings.json'));
    try {
      if (jsonDecode(settings._file.readAsStringSync()) case final Map<String, Object?> json) {
        settings._values = json;
      }
    } on FileSystemException {
      // The first run.
    } on FormatException {
      // Damaged. Nothing in it is worth more than starting over.
    }
    return settings;
  }

  T get<T extends Object>(Setting<T> setting) => setting._read(_values[setting.name]);

  /// Saves soon, so that dragging the volume does not write on every step.
  void set<T extends Object>(Setting<T> setting, T value) {
    if (value == get(setting)) return;
    _values[setting.name] = setting._write(value);
    _save ??= Timer(const Duration(milliseconds: 300), saveNow);
    notifyListeners();
  }

  /// Writes what is not saved yet, before the app closes.
  void saveNow() {
    if (_save == null) return;
    _save?.cancel();
    _save = null;
    try {
      // In two steps, so that a crash leaves the old file and not half of the new one.
      File('${_file.path}.new')
        ..writeAsStringSync(jsonEncode(_values))
        ..renameSync(_file.path);
    } on FileSystemException {
      // A full disk costs the settings, not the music.
    }
  }
}

import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:music_app/src/settings.dart';

enum _Fruit { apple, pear }

const _count = Setting('count', 1.0);
const _on = Setting('on', false);
const _fruit = Setting('fruit', _Fruit.apple, _Fruit.values);

void main() {
  late Directory dir;
  File file() => File('${dir.path}/settings.json');

  setUp(() async => dir = await Directory.systemTemp.createTemp('music_settings'));
  tearDown(() => dir.delete(recursive: true));

  test('settings survive a restart, also those of a newer version', () {
    file().writeAsStringSync('{"count": 5, "fromTheFuture": [1, 2]}');
    final settings = Settings.load(dir.path);
    expect(settings.get(_count), 5.0);
    expect(settings.get(_on), isFalse);
    var changes = 0;
    settings
      ..addListener(() => changes++)
      ..set(_on, true)
      ..set(_on, true)
      ..set(_fruit, _Fruit.pear)
      ..saveNow();
    expect(changes, 2);
    final again = Settings.load(dir.path);
    expect((again.get(_on), again.get(_fruit), again.get(_count)), (true, _Fruit.pear, 5.0));
    expect((jsonDecode(file().readAsStringSync()) as Map)['fromTheFuture'], [1, 2]);
  });

  test('what makes no sense counts as not chosen', () {
    file().writeAsStringSync('{"count": "many", "on": 1, "fruit": "plum"}');
    final settings = Settings.load(dir.path);
    expect(
      (settings.get(_on), settings.get(_fruit), settings.get(_count)),
      (false, _Fruit.apple, 1.0),
    );
    file().writeAsStringSync('{"count": ');
    expect(Settings.load(dir.path).get(_count), 1.0);
  });

  test('changes are saved without asking', () async {
    Settings.load(dir.path).set(_on, true);
    expect(file().existsSync(), isFalse);
    await Future<void>.delayed(const Duration(milliseconds: 500));
    expect(Settings.load(dir.path).get(_on), isTrue);
  });
}

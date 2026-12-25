import 'package:flutter_test/flutter_test.dart';
import 'package:music_app/src/desktop/playlist_menu.dart';
import 'package:music_app/src/desktop/track_selection.dart';
import 'package:music_app/src/smart_playlist_editor.dart';

void main() {
  test('Ctrl picks single rows and Shift picks a range from the last of them', () {
    final selection = TrackSelection()..setRows([10, 11, 12, 13, 14]);
    selection
      ..only(0)
      ..toggle(3);
    expect(selection.keys, [10, 13]);
    selection.extendTo(1);
    expect(selection.indexes, [1, 2, 3]);
    // The range turns around where it started.
    selection.extendTo(4);
    expect(selection.indexes, [3, 4]);
    expect(selection.cursor, 4);
    selection
      ..all()
      ..toggle(2);
    expect(selection.keys, [10, 11, 13, 14]);
  });

  test('the same songs stay selected when the list changes', () {
    final selection = TrackSelection()..setRows([1, 2, 3, 4]);
    selection
      ..only(1)
      ..extendTo(3)
      ..setRows([4, 9, 2]);
    expect(selection.keys, [4, 2]);
    expect(selection.cursor, 0);
    selection.setRows([9]);
    expect(selection.isEmpty, isTrue);
    expect(selection.cursor, isNull);
    selection.extendTo(0);
    expect(selection.keys, [9]);
  });

  test('a playlist file never takes the name of something else', () {
    expect(playlistPath(r'C:\Music\song.mp3'), r'C:\Music\song.mp3.m3u8');
    expect(playlistPath('/x/Mix.M3U'), '/x/Mix.M3U');
    expect(playlistFileName('AC/DC: best?'), 'AC_DC_ best_.m3u8');
    expect(playlistFileName(' .. '), 'Playlist.m3u8');
  });

  test('lengths are minutes, or minutes and seconds', () {
    expect(parseLength('4'), 240000);
    expect(parseLength(' 4:05 '), 245000);
    for (final text in ['', '4:5', '4:60', 'x', '-1']) {
      expect(parseLength(text), isNull, reason: text);
    }
  });
}

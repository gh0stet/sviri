import 'dart:math';

/// Which rows of a list are selected, with the usual rules for clicks and arrow keys that are
/// combined with Ctrl and Shift.
///
/// It remembers the keys of the rows and not their numbers, so the same songs stay selected when
/// the list changes around them.
class TrackSelection {
  List<int> _keys = const [];
  final _selected = <int>{};

  /// Where a range that is extended with Shift starts.
  int? _anchor;

  /// The row that was clicked or moved to last.
  int? _cursor;

  bool get isEmpty => _selected.isEmpty;
  int get length => _selected.length;

  bool containsKey(int key) => _selected.contains(key);

  int? get cursor => _indexOf(_cursor);

  /// The selected rows from top to bottom.
  List<int> get indexes => [
    if (_selected.isNotEmpty)
      for (var i = 0; i < _keys.length; i++)
        if (_selected.contains(_keys[i])) i,
  ];

  /// The keys of the selected rows from top to bottom.
  List<int> get keys => [for (final index in indexes) _keys[index]];

  /// The list has other rows now.
  void setRows(List<int> keys) {
    if (identical(keys, _keys)) return;
    _keys = keys;
    if (_selected.isEmpty) return;
    _selected.retainAll(keys.toSet());
    if (!_selected.contains(_cursor)) _cursor = _selected.firstOrNull;
    if (!_selected.contains(_anchor)) _anchor = _cursor;
  }

  void clear() {
    _selected.clear();
    _anchor = _cursor = null;
  }

  void only(int index) {
    _selected.clear();
    _anchor = _cursor = _keys[index];
    _selected.add(_keys[index]);
  }

  void toggle(int index) {
    final key = _keys[index];
    if (!_selected.remove(key)) _selected.add(key);
    _anchor = _cursor = key;
  }

  /// Selects everything from where the selection started to [index].
  void extendTo(int index) {
    final anchor = _indexOf(_anchor);
    if (anchor == null) return only(index);
    _selected
      ..clear()
      ..addAll(_keys.getRange(min(anchor, index), max(anchor, index) + 1));
    _cursor = _keys[index];
  }

  void all() {
    _selected.addAll(_keys);
    _cursor ??= _keys.firstOrNull;
    _anchor ??= _cursor;
  }

  int? _indexOf(int? key) {
    final index = key == null ? -1 : _keys.indexOf(key);
    return index < 0 ? null : index;
  }
}

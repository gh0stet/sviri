import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'feedback.dart';
import 'format.dart';
import 'library_model.dart';
import 'phone/phone_theme.dart';
import 'rust/api/playlists.dart';
import 'star_rating.dart';

/// What kind of value a field is compared with.
enum _Kind {
  text([.contains, .doesNotContain, .is_, .isNot, .startsWith]),
  number([.atLeast, .atMost, .is_, .isNot]),

  /// Songs are never exactly as long as someone types.
  length([.atLeast, .atMost]),
  stars([.atLeast, .atMost, .is_, .isNot]),
  date([.inLastDays, .notInLastDays]);

  const _Kind(this.ops);

  final List<RuleOp> ops;
}

const _fields = <RuleField, (String, _Kind)>{
  .title: ('Title', .text),
  .artist: ('Artist', .text),
  .album: ('Album', .text),
  .albumArtist: ('Album artist', .text),
  .genre: ('Genre', .text),
  .path: ('File path', .text),
  .year: ('Year', .number),
  .duration: ('Length', .length),
  .rating: ('Rating', .stars),
  .playCount: ('Plays', .number),
  .added: ('Added', .date),
  .lastPlayed: ('Last played', .date),
};

String _opLabel(RuleOp op) => switch (op) {
  .is_ => 'is',
  .isNot => 'is not',
  .contains => 'contains',
  .doesNotContain => 'does not contain',
  .startsWith => 'starts with',
  .atLeast => 'is at least',
  .atMost => 'is at most',
  .inLastDays => 'in the last',
  .notInLastDays => 'not in the last',
};

const _sorts = <SmartSort, String>{
  .title: 'Title',
  .artist: 'Artist',
  .album: 'Album',
  .recentlyAdded: 'Newest first',
  .recentlyPlayed: 'Last played first',
  .leastRecentlyPlayed: 'Not played for the longest first',
  .mostPlayed: 'Most played first',
  .highestRated: 'Best rated first',
  .random: 'Random',
};

/// `4:30` or `4` minutes, in milliseconds. Null if it is neither.
int? parseLength(String text) {
  final match = RegExp(r'^(\d{1,4})(?::([0-5]\d))?$').firstMatch(text.trim());
  if (match == null) return null;
  return (int.parse(match[1]!) * 60 + int.parse(match[2] ?? '0')) * 1000;
}

/// A rule while it is being edited. It can be unfinished, which a [SmartRule] cannot.
class _Rule {
  _Rule(this.field, this.op, String value, {this.stars = 4})
    : value = TextEditingController(text: value);

  factory _Rule.from(SmartRule rule) {
    final (_, kind) = _fields[rule.field]!;
    return _Rule(rule.field, rule.op, switch (kind) {
      .text => rule.text,
      .length => formatDuration(Duration(milliseconds: rule.number)),
      .number || .date || .stars => '${rule.number}',
    }, stars: kind == .stars ? rule.number.clamp(0, 5) : 4);
  }

  RuleField field;
  RuleOp op;
  final TextEditingController value;
  int stars;

  _Kind get kind => _fields[field]!.$2;

  void setField(RuleField field) {
    if (_fields[field]!.$2 != kind) value.clear();
    this.field = field;
    if (!kind.ops.contains(op)) op = kind.ops.first;
  }

  /// Null while the rule is unfinished.
  SmartRule? finish() {
    final text = value.text.trim();
    final number = switch (kind) {
      // Only "is" and "is not" make sense without a text: they find songs that lack the tag.
      .text => text.isNotEmpty || op == .is_ || op == .isNot ? 0 : null,
      .length => parseLength(text),
      .stars => stars,
      .number || .date => int.tryParse(text),
    };
    if (number == null) return null;
    return SmartRule(field: field, op: op, text: kind == .text ? text : '', number: number);
  }
}

class _Group {
  _Group({this.any = false, List<_Rule>? rules, List<_Group>? groups})
    : rules = rules ?? [],
      groups = groups ?? [];

  factory _Group.from(RuleGroup group) => _Group(
    any: group.any,
    rules: [...group.rules.map(_Rule.from)],
    groups: [...group.groups.map(_Group.from)],
  );

  bool any;
  final List<_Rule> rules;
  final List<_Group> groups;

  RuleGroup? finish() {
    final rules = [for (final rule in this.rules) ?rule.finish()];
    final groups = [for (final group in this.groups) ?group.finish()];
    if (rules.length < this.rules.length || groups.length < this.groups.length) return null;
    return RuleGroup(any: any, rules: rules, groups: groups);
  }
}

/// Opens the editor for a smart playlist, or for a new one if there are no [rules]. Returns null
/// when the user changed their mind.
Future<(String, SmartRules)?> editSmartPlaylist(
  BuildContext context,
  LibraryModel model, {
  String name = '',
  SmartRules? rules,
}) {
  final editor = _Editor(model: model, name: name, rules: rules);
  if (_narrow(context)) {
    return Navigator.push(
      context,
      MaterialPageRoute(fullscreenDialog: true, builder: (_) => editor),
    );
  }
  return showDialog(
    context: context,
    // A stray click must not throw away the rules.
    barrierDismissible: false,
    builder: (_) => editor,
  );
}

/// Whether this is a phone, where a rule does not fit on one line.
bool _narrow(BuildContext context) => MediaQuery.sizeOf(context).width < 600;

class _Editor extends StatefulWidget {
  const _Editor({required this.model, required this.name, required this.rules});

  final LibraryModel model;
  final String name;
  final SmartRules? rules;

  @override
  State<_Editor> createState() => _EditorState();
}

class _EditorState extends State<_Editor> {
  late final _name = TextEditingController(text: widget.name);
  late final _limit = TextEditingController(text: '${widget.rules?.limit ?? ''}');
  late final _filter = widget.rules == null
      ? _Group(rules: [_Rule(.genre, .contains, '')])
      : _Group.from(widget.rules!.filter);
  late SmartSort _sort = widget.rules?.sort ?? .title;

  Timer? _countSoon;
  int? _count;
  int _counts = 0;

  @override
  void initState() {
    super.initState();
    _recount();
  }

  @override
  void dispose() {
    _countSoon?.cancel();
    _name.dispose();
    _limit.dispose();
    super.dispose();
  }

  SmartRules? _finish() {
    final filter = _filter.finish();
    final limit = _limit.text.isEmpty ? null : int.parse(_limit.text);
    if (filter == null || limit == 0) return null;
    return SmartRules(filter: filter, sort: _sort, limit: limit);
  }

  void _changed() {
    setState(() {});
    _recount();
  }

  void _recount() {
    _countSoon?.cancel();
    _countSoon = Timer(const Duration(milliseconds: 200), () async {
      final rules = _finish();
      final count = ++_counts;
      final songs = rules == null
          ? null
          : await widget.model.library.countSmartTracks(rules: rules);
      if (mounted && count == _counts) setState(() => _count = songs);
    });
  }

  @override
  Widget build(BuildContext context) {
    final rules = _finish();
    final name = _name.text.trim();
    final title = Text(widget.rules == null ? 'New smart playlist' : 'Edit smart playlist');
    final songs = Text(
      rules == null
          ? 'Fill in every rule'
          : _count == null
          ? ''
          : '${countSongs(_count!)} now',
    );
    final save = FilledButton(
      onPressed: rules == null || name.isEmpty ? null : () => Navigator.pop(context, (name, rules)),
      child: Text(widget.rules == null ? 'Create' : 'Save'),
    );
    if (_narrow(context)) {
      return Scaffold(
        appBar: AppBar(
          title: title,
          actions: [Padding(padding: const EdgeInsets.only(right: 16), child: save)],
        ),
        body: SafeArea(
          child: SingleChildScrollView(
            padding: const EdgeInsets.fromLTRB(16, 8, 16, 16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [_form(), const SizedBox(height: 16), songs],
            ),
          ),
        ),
      );
    }
    return AlertDialog(
      title: title,
      content: SizedBox(width: 640, child: SingleChildScrollView(child: _form())),
      actionsAlignment: MainAxisAlignment.spaceBetween,
      actions: [
        Padding(padding: const EdgeInsets.only(left: 16), child: songs),
        Row(
          mainAxisSize: MainAxisSize.min,
          spacing: 8,
          children: [
            TextButton(onPressed: () => Navigator.pop(context), child: const Text('Cancel')),
            save,
          ],
        ),
      ],
    );
  }

  Widget _sortChoice() {
    final narrow = _narrow(context);
    final choice = _Choice(
      value: _sort,
      labels: _sorts,
      expand: narrow,
      onChanged: (sort) {
        _sort = sort;
        _changed();
      },
    );
    return Row(
      mainAxisSize: narrow ? MainAxisSize.max : MainAxisSize.min,
      spacing: 12,
      children: [
        const Text('Sort by'),
        if (narrow) Expanded(child: choice) else choice,
      ],
    );
  }

  Widget _form() => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    mainAxisSize: MainAxisSize.min,
    children: [
      const SizedBox(height: 8),
      TextField(
        controller: _name,
        autofocus: widget.rules == null,
        onChanged: (_) => setState(() {}),
        decoration: const InputDecoration(labelText: 'Name', border: OutlineInputBorder()),
      ),
      const SizedBox(height: 16),
      _GroupEditor(group: _filter, onChanged: _changed),
      const Divider(height: 32),
      SizedBox(
        width: double.infinity,
        // Two lines on a phone.
        child: Wrap(
          alignment: WrapAlignment.spaceBetween,
          crossAxisAlignment: WrapCrossAlignment.center,
          runSpacing: 16,
          children: [
            _sortChoice(),
            Wrap(
              crossAxisAlignment: WrapCrossAlignment.center,
              spacing: 12,
              children: [
                const Text('Keep the first'),
                SizedBox(
                  width: 72,
                  child: TextField(
                    controller: _limit,
                    onChanged: (_) => _changed(),
                    keyboardType: TextInputType.number,
                    inputFormatters: _digits(6),
                    decoration: const InputDecoration(isDense: true, hintText: 'all'),
                  ),
                ),
                const Text('songs'),
              ],
            ),
          ],
        ),
      ),
    ],
  );
}

List<TextInputFormatter> _digits(int most) => [
  FilteringTextInputFormatter.digitsOnly,
  LengthLimitingTextInputFormatter(most),
];

class _Choice<T> extends StatelessWidget {
  const _Choice({
    required this.value,
    required this.labels,
    required this.onChanged,
    this.expand = false,
  });

  final T value;
  final Map<T, String> labels;
  final ValueChanged<T> onChanged;

  /// Takes the whole width, and shortens a label that needs more.
  final bool expand;

  @override
  Widget build(BuildContext context) {
    if (!_narrow(context)) return _button(context);
    return Container(
      height: 48,
      padding: const EdgeInsets.only(left: 14, right: 8),
      decoration: BoxDecoration(
        color: Theme.of(context).inputDecorationTheme.fillColor,
        border: Border.all(color: context.colors.outline),
        borderRadius: BorderRadius.circular(12),
      ),
      child: DropdownButtonHideUnderline(child: _button(context)),
    );
  }

  Widget _button(BuildContext context) => DropdownButton<T>(
    value: value,
    isExpanded: expand,
    isDense: true,
    icon: _narrow(context) ? const Icon(Icons.expand_more, size: 20) : null,
    focusColor: Colors.transparent,
    style: Theme.of(context).textTheme.bodyMedium?.copyWith(fontSize: _narrow(context) ? 15 : null),
    items: [
      for (final MapEntry(:key, :value) in labels.entries)
        DropdownMenuItem(
          value: key,
          child: Text(value, maxLines: 1, overflow: TextOverflow.ellipsis),
        ),
    ],
    onChanged: (value) {
      if (value is T) onChanged(value);
    },
  );
}

/// A list of rules, which can hold smaller groups with their own "all" or "any".
class _GroupEditor extends StatelessWidget {
  const _GroupEditor({super.key, required this.group, required this.onChanged, this.onRemove});

  final _Group group;
  final VoidCallback onChanged;

  /// Null for the outermost group.
  final VoidCallback? onRemove;

  @override
  Widget build(BuildContext context) {
    final onRemove = this.onRemove;
    final content = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            Expanded(
              child: Wrap(
                spacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  const Text('Songs that match'),
                  _Choice(
                    value: group.any,
                    labels: const {false: 'all of these', true: 'any of these'},
                    onChanged: (any) {
                      group.any = any;
                      onChanged();
                    },
                  ),
                ],
              ),
            ),
            if (onRemove != null)
              IconButton(
                tooltip: 'Remove this group',
                iconSize: 18,
                icon: const Icon(Icons.close),
                onPressed: onRemove,
              ),
          ],
        ),
        for (final rule in group.rules)
          _RuleEditor(
            key: ObjectKey(rule),
            rule: rule,
            onChanged: onChanged,
            onRemove: () {
              group.rules.remove(rule);
              onChanged();
            },
          ),
        for (final inner in group.groups)
          _GroupEditor(
            key: ObjectKey(inner),
            group: inner,
            onChanged: onChanged,
            onRemove: () {
              group.groups.remove(inner);
              onChanged();
            },
          ),
        Wrap(
          children: [
            TextButton.icon(
              onPressed: () {
                group.rules.add(_Rule(.genre, .contains, ''));
                onChanged();
              },
              icon: const Icon(Icons.add),
              label: const Text('Add rule'),
            ),
            if (onRemove == null)
              TextButton.icon(
                onPressed: () {
                  final rule = _Rule(.genre, .contains, '');
                  group.groups.add(_Group(any: !group.any, rules: [rule]));
                  onChanged();
                },
                icon: const Icon(Icons.playlist_add),
                label: const Text('Add group'),
              ),
          ],
        ),
      ],
    );
    if (onRemove == null) return content;
    return Container(
      margin: const EdgeInsets.symmetric(vertical: 8),
      padding: const EdgeInsets.fromLTRB(12, 4, 4, 4),
      decoration: BoxDecoration(
        border: Border.all(color: Theme.of(context).colorScheme.outlineVariant),
        borderRadius: BorderRadius.circular(8),
      ),
      child: content,
    );
  }
}

class _RuleEditor extends StatelessWidget {
  const _RuleEditor({
    super.key,
    required this.rule,
    required this.onChanged,
    required this.onRemove,
  });

  final _Rule rule;
  final VoidCallback onChanged;
  final VoidCallback onRemove;

  Widget _value(BuildContext context) {
    if (rule.kind == .stars && _narrow(context)) {
      return StarRating(
        stars: rule.stars,
        size: 40,
        onRate: (stars) {
          rule.stars = stars;
          onChanged();
        },
      );
    }
    if (rule.kind == .stars) {
      return Align(
        alignment: Alignment.centerLeft,
        child: _Choice(
          value: rule.stars,
          labels: const {
            0: 'not rated',
            1: '1 star',
            2: '2 stars',
            3: '3 stars',
            4: '4 stars',
            5: '5 stars',
          },
          onChanged: (stars) {
            rule.stars = stars;
            onChanged();
          },
        ),
      );
    }
    return TextField(
      controller: rule.value,
      onChanged: (_) => onChanged(),
      keyboardType: switch (rule.kind) {
        .number || .date => TextInputType.number,
        _ => null,
      },
      inputFormatters: switch (rule.kind) {
        .number || .date => _digits(5),
        _ => null,
      },
      decoration: InputDecoration(
        isDense: true,
        hintText: rule.kind == .length ? 'minutes, or 4:30' : null,
        suffixText: rule.kind == .date ? 'days' : null,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final narrow = _narrow(context);
    final field = _Choice(
      value: rule.field,
      expand: narrow,
      labels: {for (final MapEntry(:key, :value) in _fields.entries) key: value.$1},
      onChanged: (field) {
        rule.setField(field);
        onChanged();
      },
    );
    final op = _Choice(
      value: rule.op,
      expand: narrow,
      // A playlist from another device can use one that is not offered here.
      labels: {
        for (final op in {...rule.kind.ops, rule.op}) op: _opLabel(op),
      },
      onChanged: (op) {
        rule.op = op;
        onChanged();
      },
    );
    final remove = IconButton(
      tooltip: 'Remove this rule',
      iconSize: 18,
      icon: const Icon(Icons.close),
      onPressed: onRemove,
    );
    return Container(
      margin: EdgeInsets.symmetric(vertical: narrow ? 5 : 4),
      padding: narrow ? const EdgeInsets.fromLTRB(14, 12, 4, 12) : null,
      decoration: narrow
          ? BoxDecoration(color: context.notice, borderRadius: BorderRadius.circular(16))
          : null,
      child: narrow
          ? Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    spacing: 8,
                    children: [
                      Row(
                        spacing: 8,
                        children: [
                          Expanded(child: field),
                          Expanded(child: op),
                        ],
                      ),
                      _value(context),
                    ],
                  ),
                ),
                remove,
              ],
            )
          : Row(
              spacing: 12,
              children: [
                field,
                op,
                Expanded(child: _value(context)),
                remove,
              ],
            ),
    );
  }
}

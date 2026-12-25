import 'package:material_ui/material_ui.dart';

class SearchField extends StatelessWidget {
  const SearchField({
    super.key,
    required this.controller,
    required this.onChanged,
    this.focusNode,
    this.outlined = false,
  });

  final TextEditingController controller;
  final FocusNode? focusNode;

  /// With a line around it, for a field that does not fill its row.
  final bool outlined;

  /// Also called when the clear button empties the field.
  final ValueChanged<String> onChanged;

  @override
  Widget build(BuildContext context) => TextField(
    controller: controller,
    focusNode: focusNode,
    onChanged: onChanged,
    textInputAction: TextInputAction.search,
    textAlignVertical: TextAlignVertical.center,
    decoration: InputDecoration(
      hintText: 'Search',
      prefixIcon: const Icon(Icons.search),
      border: outlined
          ? OutlineInputBorder(borderRadius: BorderRadius.circular(10))
          : InputBorder.none,
      filled: outlined,
      fillColor: Theme.of(context).colorScheme.surfaceContainerLow,
      isDense: outlined,
      // The default density puts the text below the middle of the icons on desktop.
      visualDensity: VisualDensity.standard,
      suffixIcon: ValueListenableBuilder(
        valueListenable: controller,
        builder: (_, value, _) => value.text.isEmpty
            ? const SizedBox.shrink()
            : IconButton(
                tooltip: 'Clear search',
                icon: const Icon(Icons.close),
                onPressed: () {
                  controller.clear();
                  onChanged('');
                },
              ),
      ),
    ),
  );
}

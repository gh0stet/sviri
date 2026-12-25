import 'package:material_ui/material_ui.dart';

import 'library_model.dart';

/// Opens a menu at a place on the screen, and does what was chosen.
Future<void> showContextMenu(
  BuildContext context,
  Offset position,
  List<PopupMenuEntry<VoidCallback>> items,
) async {
  final overlay = Overlay.of(context).context.findRenderObject()! as RenderBox;
  final action = await showMenu<VoidCallback>(
    context: context,
    position: RelativeRect.fromRect(position & Size.zero, Offset.zero & overlay.size),
    items: items,
  );
  action?.call();
}

PopupMenuItem<VoidCallback> menuItem(String label, VoidCallback action) =>
    PopupMenuItem(height: 36, value: action, child: Text(label));

/// Says at the bottom of the window what has just happened.
void notify(BuildContext context, String text, {VoidCallback? undo}) {
  ScaffoldMessenger.of(context)
    ..hideCurrentSnackBar()
    ..showSnackBar(
      SnackBar(
        content: Text(text),
        behavior: SnackBarBehavior.floating,
        // Next to the edges on a phone, in the middle of a window.
        width: MediaQuery.sizeOf(context).width < 512 ? null : 480,
        persist: false,
        duration: Duration(seconds: undo == null ? 4 : 8),
        action: undo == null ? null : SnackBarAction(label: 'Undo', onPressed: undo),
      ),
    );
}

/// Runs [action] and says so if it fails.
Future<void> attempt(BuildContext context, String what, Future<void> Function() action) async {
  try {
    await action();
  } on Object catch (e) {
    if (context.mounted) notify(context, 'Could not $what: ${describeError(e)}');
  }
}

/// `1 song` or `7 songs`
String countSongs(int n) => n == 1 ? '1 song' : '$n songs';

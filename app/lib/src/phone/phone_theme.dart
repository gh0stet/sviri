import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoPageTransitionsBuilder;
import 'package:material_ui/material_ui.dart';

import '../theme.dart';

/// The look of the app with sizes for fingers.
ThemeData phoneTheme(Brightness brightness) {
  final base = sviriTheme(brightness);
  final colors = base.colorScheme;
  final button = RoundedRectangleBorder(borderRadius: BorderRadius.circular(14));
  const label = TextStyle(fontFamily: 'Onest', fontSize: 16, fontWeight: FontWeight.w600);
  OutlineInputBorder line(Color color, double width) => OutlineInputBorder(
    borderRadius: BorderRadius.circular(12),
    borderSide: BorderSide(color: color, width: width),
  );
  return base.copyWith(
    // Pages come from the right and push the one before a little aside.
    pageTransitionsTheme: const PageTransitionsTheme(
      builders: {TargetPlatform.android: CupertinoPageTransitionsBuilder()},
    ),
    appBarTheme: AppBarTheme(
      backgroundColor: colors.surface,
      scrolledUnderElevation: 0,
      titleTextStyle: TextStyle(
        fontFamily: 'Onest',
        fontSize: 21,
        fontWeight: FontWeight.w700,
        color: colors.onSurface,
      ),
      iconTheme: IconThemeData(color: colors.primary),
      actionsIconTheme: IconThemeData(color: colors.primary),
    ),
    iconButtonTheme: IconButtonThemeData(
      style: IconButton.styleFrom(foregroundColor: colors.primary),
    ),
    filledButtonTheme: FilledButtonThemeData(
      style: FilledButton.styleFrom(
        shape: button,
        minimumSize: const Size(48, 48),
        textStyle: label.copyWith(fontSize: 15),
      ),
    ),
    textButtonTheme: TextButtonThemeData(
      style: TextButton.styleFrom(
        shape: button,
        minimumSize: const Size(48, 48),
        textStyle: label.copyWith(fontSize: 14.5),
      ),
    ),
    bottomSheetTheme: BottomSheetThemeData(
      backgroundColor: colors.brightness == Brightness.dark
          ? colors.surfaceContainer
          : colors.surface,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(28)),
      ),
      dragHandleColor: colors.outline,
      dragHandleSize: const Size(40, 4),
    ),
    popupMenuTheme: base.popupMenuTheme.copyWith(iconColor: colors.primary),
    dialogTheme: DialogThemeData(
      backgroundColor: colors.surfaceContainerHigh,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(24)),
    ),
    snackBarTheme: SnackBarThemeData(
      behavior: SnackBarBehavior.floating,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(14)),
    ),
    inputDecorationTheme: InputDecorationTheme(
      filled: true,
      fillColor: colors.brightness == Brightness.dark ? colors.surfaceContainer : Colors.white,
      contentPadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 14),
      border: line(colors.outline, 1),
      enabledBorder: line(colors.outline, 1),
      focusedBorder: line(colors.primary, 2),
    ),
  );
}

/// The colours of the phone app that depend on the theme in a way of their own.
extension PhoneColors on BuildContext {
  ColorScheme get colors => Theme.of(this).colorScheme;
  bool get isDark => colors.brightness == Brightness.dark;

  /// Behind the current tab and the chosen one of several, and what is on it.
  Color get chosen => isDark ? SviriColors.peach : const Color(0xFFFEE1D3);
  Color get onChosen => isDark ? SviriColors.deep : SviriColors.burgundy;

  /// Behind the others.
  Color get choice => isDark ? const Color(0xFF2E262C) : const Color(0xFFFDEDEA);

  /// Behind the second button next to a filled one.
  Color get quietButton => isDark ? const Color(0xFF2E262C) : const Color(0xFFFEE1D3);

  /// Behind a group of settings, and behind a notice.
  Color get card => isDark ? const Color(0xFF1E191D) : const Color(0xFFFDEDEA);
  Color get notice => isDark ? const Color(0xFF2D121E) : const Color(0xFFFDEDEA);

  /// Behind a selected song.
  Color get selected => isDark ? const Color(0xFF3A1526) : const Color(0xFFFEE1D3);

  /// The part of the player below the cover.
  Color get playerPanel => isDark ? const Color(0xFF1E191D) : const Color(0xFFFEF9F6);
}

/// On the burgundy parts, which are the same in both themes.
const onBurgundy = Colors.white;
const onBurgundyMuted = Color(0xFFFEE1D3);

/// The part of the song that has not been played yet, on burgundy.
const unplayed = Color(0xFF8F4A62);

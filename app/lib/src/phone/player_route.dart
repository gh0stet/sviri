import 'dart:io';

import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../motion.dart';
import '../theme.dart';

/// Ties the cover in the small player to the large one, which grows out of it.
const coverTag = 'player cover';

/// Straight and square all the way. Flutter's own way is an arc, which stretches the picture.
Tween<Rect?> coverWay(Rect? from, Rect? to) => RectTween(begin: from, end: to);

/// The cover on its way between the two. The picture is the same one all the way, because loading
/// another size would leave holes.
HeroFlightShuttleBuilder coverFlight(String? path) =>
    (_, animation, _, _, _) => AnimatedBuilder(
      animation: animation,
      builder: (context, picture) =>
          ClipRRect(borderRadius: BorderRadius.circular(8 + 10 * animation.value), child: picture),
      child: flyingCover(path),
    );

/// Fills whatever size it is given.
Widget flyingCover(String? path) => path == null || path.isEmpty
    ? const FittedBox(child: Cover(path: null, size: 240, radius: 0))
    : ColoredBox(
        color: SviriColors.raised,
        child: Image.file(File(path), fit: BoxFit.cover, gaplessPlayback: true),
      );

/// The player comes up from the bottom, and a finger can pull it down again.
class PlayerRoute extends PageRoute<void> {
  PlayerRoute({required this.builder}) : super(settings: const RouteSettings(name: 'player'));

  final WidgetBuilder builder;

  @override
  Duration get transitionDuration => Motion.long;
  @override
  Duration get reverseTransitionDuration => const Duration(milliseconds: 320);
  @override
  bool get maintainState => true;
  @override
  Color? get barrierColor => null;
  @override
  String? get barrierLabel => null;

  @override
  Widget buildPage(BuildContext context, Animation<double> _, Animation<double> _) =>
      _Pull(route: this, child: builder(context));

  @override
  Widget buildTransitions(
    BuildContext context,
    Animation<double> animation,
    Animation<double> _,
    Widget child,
  ) {
    // Under a finger the page has to be where the finger is.
    final moved = navigator!.userGestureInProgress
        ? animation
        : CurvedAnimation(
            parent: animation,
            // Those of the cover, which Flutter moves by itself.
            curve: Curves.fastOutSlowIn,
            reverseCurve: Curves.fastOutSlowIn.flipped,
          );
    return AnimatedBuilder(
      animation: moved,
      child: child,
      builder: (context, child) {
        final away = 1 - moved.value;
        return Stack(
          fit: StackFit.expand,
          children: [
            if (away > 0)
              IgnorePointer(child: ColoredBox(color: Color.fromRGBO(0, 0, 0, 0.5 * moved.value))),
            FractionalTranslation(
              translation: Offset(0, away),
              child: ClipRRect(
                borderRadius: BorderRadius.vertical(top: Radius.circular(away == 0 ? 0 : 28)),
                child: child,
              ),
            ),
          ],
        );
      },
    );
  }

  bool _pulled = false;

  void _start() {
    // With the lyrics or the queue open, the page does not close but shows the cover again.
    if (!isCurrent || popDisposition != RoutePopDisposition.pop || !animation!.isCompleted) return;
    _pulled = true;
    navigator!.didStartUserGesture();
  }

  void _pull(double part) {
    if (_pulled) controller!.value -= part;
  }

  void _letGo(double velocity) {
    if (!_pulled) {
      if (velocity > 300) navigator?.maybePop();
      return;
    }
    _pulled = false;
    final (host, motion) = (navigator!, controller!);
    final away = velocity.abs() > 300 ? velocity > 0 : motion.value < 0.6;
    if (away) {
      host.pop();
      if (motion.isAnimating) {
        motion.animateBack(0, duration: Motion.medium, curve: Motion.standard);
      }
    } else {
      motion.animateTo(1, duration: Motion.medium, curve: Motion.standard);
    }
    if (!motion.isAnimating) return host.didStopUserGesture();
    late final AnimationStatusListener done;
    done = (status) {
      if (status.isAnimating) return;
      host.didStopUserGesture();
      motion.removeStatusListener(done);
    };
    motion.addStatusListener(done);
  }
}

class _Pull extends StatelessWidget {
  const _Pull({required this.route, required this.child});

  final PlayerRoute route;
  final Widget child;

  @override
  Widget build(BuildContext context) => GestureDetector(
    behavior: HitTestBehavior.translucent,
    onVerticalDragStart: (_) => route._start(),
    onVerticalDragUpdate: (drag) => route._pull(drag.primaryDelta! / context.size!.height),
    onVerticalDragEnd: (drag) => route._letGo(drag.primaryVelocity ?? 0),
    onVerticalDragCancel: () => route._letGo(0),
    child: child,
  );
}

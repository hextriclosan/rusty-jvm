package samples.stackwalker;

import java.lang.StackWalker.Option;
import java.lang.StackWalker.StackFrame;
import java.util.List;
import java.util.Set;
import java.util.function.Supplier;
import java.util.stream.Collectors;

/**
 * Walks of the stack by java.lang.StackWalker: the class of the caller of a method, the
 * frames of a chain of calls with their methods and lines, a stack that is deeper than one
 * batch of frames, a walk that takes only a few of the frames, a frame as an element of a
 * stack trace, a walk from inside a lambda, a walk that has only the classes of the frames,
 * and a walk inside the function of another walk.
 */
public class StackWalkerExample {
    static final StackWalker WALKER = StackWalker.getInstance(Option.RETAIN_CLASS_REFERENCE);

    static class Asked {
        static Class<?> whoCalls() {
            return WALKER.getCallerClass();
        }

        Class<?> whoCallsAnObject() {
            return WALKER.getCallerClass();
        }
    }

    static class Other {
        static Class<?> ask() {
            return Asked.whoCalls();
        }
    }

    public static void main(String[] args) {
        System.out.println("caller: " + Asked.whoCalls().getName());
        System.out.println("caller of an object: " + new Asked().whoCallsAnObject().getName());
        System.out.println("caller in another class: " + Other.ask().getName());
        Supplier<Class<?>> fromALambda = () -> Asked.whoCalls();
        System.out.println("caller in a lambda: " + fromALambda.get().getName());

        System.out.println("frames: " + first());
        System.out.println("deep: " + deep(100));
        System.out.println("a few: " + aFew());
        System.out.println("element: " + element());
        System.out.println("classes only: " + classesOnly());
        System.out.println("inside a walk: " + insideAWalk());
        System.out.println("no walker frames: " + noWalkerFrames());
    }

    static List<String> first() {
        return second();
    }

    static List<String> second() {
        return third(7);
    }

    // the frames of this chain: each with its class, its method, its descriptor and its line
    static List<String> third(int unused) {
        return WALKER.walk(frames -> frames
                .map(frame -> frame.getDeclaringClass().getSimpleName() + "." + frame.getMethodName()
                        + frame.getDescriptor() + ":" + frame.getLineNumber()
                        + (frame.isNativeMethod() ? " native" : "")
                        + (frame.getByteCodeIndex() >= 0 ? "" : " no bci"))
                .collect(Collectors.toList()));
    }

    // a stack with more frames than a batch has: every frame of the recursion is in the walk
    static String deep(int depth) {
        if (depth > 0) {
            return deep(depth - 1);
        }
        long ofTheRecursion = WALKER.walk(frames -> frames
                .filter(frame -> frame.getMethodName().equals("deep"))
                .count());
        String oldest = WALKER.walk(frames -> frames
                .reduce((newer, older) -> older)
                .map(StackFrame::getMethodName)
                .orElse("none"));
        return ofTheRecursion + " frames of the recursion, the oldest frame is " + oldest;
    }

    // a walk that stops after two frames, and one that skips the first
    static String aFew() {
        List<String> two = WALKER.walk(frames -> frames
                .limit(2)
                .map(StackFrame::getMethodName)
                .collect(Collectors.toList()));
        String second = WALKER.walk(frames -> frames
                .skip(1)
                .findFirst()
                .map(StackFrame::getMethodName)
                .orElse("none"));
        return two + " " + second;
    }

    static String element() {
        StackTraceElement element = WALKER.walk(frames -> frames.findFirst().get()).toStackTraceElement();
        return element + " | " + element.getClassName() + " " + element.getMethodName() + " "
                + element.getFileName() + " " + element.getLineNumber() + " " + element.isNativeMethod();
    }

    // with the method dropped, a frame has its class and nothing of its method
    static String classesOnly() {
        StackWalker walker = StackWalker.getInstance(
                Set.of(Option.RETAIN_CLASS_REFERENCE, Option.DROP_METHOD_INFO));
        return walker.walk(frames -> frames
                .limit(2)
                .map(frame -> {
                    try {
                        return frame.getMethodName();
                    } catch (UnsupportedOperationException e) {
                        return frame.getDeclaringClass().getSimpleName() + " with no method";
                    }
                })
                .collect(Collectors.toList())).toString();
    }

    // the function of a walk starts another walk, and the first one goes on after it
    static String insideAWalk() {
        return WALKER.walk(outer -> outer
                .limit(3)
                .map(frame -> frame.getMethodName() + "/" + WALKER.walk(inner -> inner.count() > 3))
                .collect(Collectors.joining(" ")));
    }

    // no frame of the walker itself is in a walk
    static boolean noWalkerFrames() {
        return WALKER.walk(frames -> frames
                .noneMatch(frame -> frame.getClassName().startsWith("java.lang.Stack")));
    }
}

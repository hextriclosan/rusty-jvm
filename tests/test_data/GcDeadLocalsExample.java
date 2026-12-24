package samples.gc;

import java.lang.ref.WeakReference;
import java.util.concurrent.CountDownLatch;

/**
 * When a local variable stops keeping its object: not when it is last used, but where the method
 * gets with the variable set on one way and not on another, as it does past the loop or the
 * branch the variable is declared in. Each method makes an object that only a local variable
 * refers to, besides a weak reference, and tells whether a collection takes it.
 */
public class GcDeadLocalsExample {
    static WeakReference<Object> weak;
    static int calls;

    static boolean collected() {
        System.gc();
        return weak.get() == null;
    }

    static void use(Object o) {
        if (o == null) {
            throw new IllegalStateException("no object");
        }
        calls++;
    }

    static void mayThrow(boolean doIt) {
        if (doIt) {
            throw new IllegalStateException("thrown");
        }
    }

    static void afterLoop(int rounds) {
        for (int i = 0; i < rounds; i++) {
            Object o = new Object();
            weak = new WeakReference<>(o);
            use(o);
        }
        System.out.println("declared in a loop, after the loop: " + collected());
    }

    static void nextRound() {
        for (int i = 0; i < 2; i++) {
            if (i == 1) {
                System.out.println("declared in a loop, in the next round before it is set: " + collected());
            }
            Object o = new Object();
            weak = new WeakReference<>(o);
            use(o);
        }
    }

    static void forEach(Object[] objects) {
        for (Object o : objects) {
            weak = new WeakReference<>(o);
        }
        objects[0] = null;
        System.out.println("the variable of a for-each loop, after the loop: " + collected());
    }

    static void afterBranch(boolean taken) {
        if (taken) {
            Object o = new Object();
            weak = new WeakReference<>(o);
            use(o);
        }
        System.out.println("declared in a branch, after it: " + collected());
    }

    static void afterSwitch(int which) {
        switch (which) {
            case 1: {
                Object o = new Object();
                weak = new WeakReference<>(o);
                use(o);
                break;
            }
            default:
                calls++;
        }
        System.out.println("declared in a case of a switch, after it: " + collected());
    }

    static void afterBlock() {
        {
            Object o = new Object();
            weak = new WeakReference<>(o);
            use(o);
        }
        System.out.println("declared in a block there is one way through, after it: " + collected());
    }

    static void slotTaken() {
        {
            Object o = new Object();
            weak = new WeakReference<>(o);
            use(o);
        }
        {
            int taken = calls++;
            calls += taken;
        }
        System.out.println("its place taken by an int: " + collected());
    }

    static void neverUsedAgain() {
        Object o = new Object();
        weak = new WeakReference<>(o);
        System.out.println("in scope and never used again: " + collected());
    }

    static void usedLater() {
        Object o = new Object();
        weak = new WeakReference<>(o);
        System.out.println("in scope and used later: " + collected());
        use(o);
    }

    static void setToNull() {
        Object o = new Object();
        weak = new WeakReference<>(o);
        o = null;
        System.out.println("set to null: " + collected());
    }

    static void inHandler() {
        try {
            int first = calls;
            Object o = new Object();
            weak = new WeakReference<>(o);
            mayThrow(true);
            use(o);
            calls += first;
        } catch (IllegalStateException e) {
            System.out.println("declared in a try block, in its handler: " + collected());
        }
    }

    static void setBeforeAnythingThrows() {
        try {
            int first = 0;
            Object o = null;
            o = new Object();
            weak = new WeakReference<>(o);
            mayThrow(true);
            use(o);
            calls += first;
        } catch (IllegalStateException e) {
            System.out.println("set in a try block before anything there may throw, in its handler: " + collected());
        }
    }

    static void declaredBeforeTry() {
        Object o = null;
        try {
            o = new Object();
            weak = new WeakReference<>(o);
            mayThrow(true);
        } catch (IllegalStateException e) {
            System.out.println("declared before a try block and set in it, in its handler: " + collected());
        }
        use(weak);
    }

    static void afterTry(boolean doThrow) {
        try {
            int first = calls;
            Object o = new Object();
            weak = new WeakReference<>(o);
            mayThrow(doThrow);
            use(o);
            calls += first;
        } catch (IllegalStateException e) {
            calls++;
        }
        System.out.println("declared in a try block, after the statement"
                + (doThrow ? " that threw: " : ": ") + collected());
    }

    static void placeSharedWithTheHandler(boolean doThrow) {
        try {
            Object o = new Object();
            weak = new WeakReference<>(o);
            mayThrow(doThrow);
            use(o);
        } catch (IllegalStateException e) {
            calls++;
        }
        System.out.println("its place the handler's exception takes as well, after the statement"
                + (doThrow ? " that threw: " : ": ") + collected());
    }

    static void parameter(Object given) {
        weak = new WeakReference<>(given);
        System.out.println("a parameter never used again: " + collected());
    }

    static void parameterSetAnew(Object given, boolean anew) {
        weak = new WeakReference<>(given);
        if (anew) {
            given = new Object();
        }
        System.out.println("a parameter " + (anew ? "set anew" : "left as it was") + " on the way: " + collected());
        use(given);
    }

    static void callee() {
        System.out.println("the caller's, declared in a loop that is over: " + collected());
    }

    static void caller() {
        for (int i = 0; i < 1; i++) {
            Object o = new Object();
            weak = new WeakReference<>(o);
            use(o);
        }
        callee();
    }

    static void waiting(CountDownLatch ready, CountDownLatch done) throws InterruptedException {
        for (int i = 0; i < 1; i++) {
            Object o = new Object();
            weak = new WeakReference<>(o);
            use(o);
        }
        Object kept = new Object();
        ready.countDown();
        done.await();
        use(kept);
    }

    static void ofAWaitingThread() throws InterruptedException {
        CountDownLatch ready = new CountDownLatch(1);
        CountDownLatch done = new CountDownLatch(1);
        Thread thread = new Thread(() -> {
            try {
                waiting(ready, done);
            } catch (InterruptedException e) {
                throw new IllegalStateException(e);
            }
        });
        thread.start();
        ready.await();
        System.out.println("of a thread that waits, declared in a loop that is over: " + collected());
        done.countDown();
        thread.join();
    }

    public static void main(String[] args) throws InterruptedException {
        afterLoop(3);
        nextRound();
        forEach(new Object[] {new Object()});
        afterBranch(true);
        afterSwitch(1);
        afterBlock();
        slotTaken();
        neverUsedAgain();
        usedLater();
        setToNull();
        inHandler();
        setBeforeAnythingThrows();
        declaredBeforeTry();
        afterTry(false);
        afterTry(true);
        placeSharedWithTheHandler(false);
        placeSharedWithTheHandler(true);
        parameter(new Object());
        parameterSetAnew(new Object(), true);
        parameterSetAnew(new Object(), false);
        caller();
        ofAWaitingThread();
    }
}

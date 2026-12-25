package samples.gc;

import java.lang.ref.PhantomReference;
import java.lang.ref.ReferenceQueue;
import java.lang.ref.WeakReference;
import java.util.HashMap;
import java.util.Map;

/**
 * Finalization: an object of a class that overrides finalize() is not collected when nothing
 * refers to it anymore. It is handed to the Finalizer thread first, which calls its finalize()
 * once; the object and what it refers to stay until then, and go at a collection after that,
 * unless the finalizer has put the object where the program gets at it again.
 *
 * With an argument of "disabled", the program is run with --finalization=disabled and tells what
 * comes of a finalizer then: nothing.
 *
 * The Finalizer thread takes its time, more of it on a slow machine. The system property
 * "patience" says for how many seconds at most the program waits for it each time.
 */
@SuppressWarnings({"deprecation", "removal"})
public class GcFinalizationExample {
    /** How long to wait for what the Finalizer thread is to do, in milliseconds: a minute. */
    static final long PATIENCE = Long.getLong("patience", 60) * 1000;

    /** What the finalizers noted, and how many times each. */
    static final Map<String, Integer> noted = new HashMap<>();
    static int notes;

    static void note(String what) {
        synchronized (noted) {
            noted.put(what, noted.getOrDefault(what, 0) + 1);
            notes++;
        }
    }

    static int count(String what) {
        synchronized (noted) {
            return noted.getOrDefault(what, 0);
        }
    }

    static int notes() {
        synchronized (noted) {
            return notes;
        }
    }

    /**
     * Collects until `what` was noted `times` times, as long as there is patience. After a
     * collection the Finalizer thread is left alone for as long as it gets somewhere: another
     * collection would only be in its way.
     */
    static boolean notedAfterAWhile(String what, int times) throws InterruptedException {
        long deadline = System.nanoTime() + PATIENCE * 1_000_000;
        while (count(what) < times && System.nanoTime() < deadline) {
            System.gc();
            int before;
            do {
                before = notes();
                Thread.sleep(50);
            } while (notes() > before && count(what) < times);
        }
        return count(what) >= times;
    }

    /** Collects until a phantom reference gets to `queue`, as long as there is patience. */
    static boolean goneAfterAWhile(ReferenceQueue<Object> queue) throws InterruptedException {
        long deadline = System.nanoTime() + PATIENCE * 1_000_000;
        while (System.nanoTime() < deadline) {
            System.gc();
            if (queue.remove(100) != null) {
                return true;
            }
        }
        return false;
    }

    /** Notes its name when it is finalized, and what it holds. */
    static class Finalized {
        final String name;
        final StringBuilder held = new StringBuilder("its own");

        Finalized(String name) {
            this.name = name;
        }

        @Override
        protected void finalize() {
            note(name + " with " + held);
        }
    }

    static class Inherits extends Finalized {
        Inherits() {
            super("of a subclass");
        }
    }

    static class Quiet extends Finalized {
        Quiet() {
            super("quiet");
        }

        @Override
        protected void finalize() {
        }
    }

    static class NeverMade extends Finalized {
        NeverMade(int unused) {
            super("never made");
        }
    }

    static class HalfMade extends Finalized {
        HalfMade() {
            super("half made");
            throw new IllegalStateException("in the constructor");
        }
    }

    static class Throwing extends Finalized {
        Throwing() {
            super("throwing");
        }

        @Override
        protected void finalize() {
            super.finalize();
            throw new IllegalStateException("in the finalizer");
        }
    }

    static class Cloned extends Finalized implements Cloneable {
        Cloned() {
            super("cloned");
        }

        void makeAnother() throws CloneNotSupportedException {
            clone();
        }
    }

    static class Paired extends Finalized {
        Paired other;

        Paired() {
            super("one of a pair");
        }
    }

    // what the watched object is looked at through
    static WeakReference<Object> weakToIt;
    static WeakReference<Object> weakToWhatItHolds;
    static PhantomReference<Object> phantomToIt;
    static final ReferenceQueue<Object> phantoms = new ReferenceQueue<>();

    static class Watched extends Finalized {
        Watched() {
            super("watched");
        }

        @Override
        protected void finalize() {
            note("watched, its weak reference cleared: " + (weakToIt.get() == null)
                    + ", that to what it holds: " + (weakToWhatItHolds.get() == null)
                    + ", its phantom reference: " + phantomToIt.refersTo(null)
                    + ", what it holds: " + held);
        }
    }

    /** Holds a weak reference of its own, to an object nothing else refers to. */
    static class HoldsWeak extends Finalized {
        final WeakReference<Object> ownWeak = new WeakReference<>(new StringBuilder("still there"));

        HoldsWeak() {
            super("holds weak");
        }

        @Override
        protected void finalize() {
            // Whole, if no collection came between the one that found this object and now; cleared,
            // if one did. Never a reference to what is no longer there.
            Object referent = ownWeak.get();
            note("a weak reference of its own is whole or cleared: "
                    + (referent == null || referent.toString().equals("still there")));
        }
    }

    static Object saved;

    static class Saved extends Finalized {
        Saved() {
            super("saved");
        }

        @Override
        protected void finalize() {
            // before it is noted, which is what the program waits for
            saved = this;
            super.finalize();
        }
    }

    static int explode() {
        throw new IllegalStateException("before the constructor");
    }

    static void makeWatched() {
        Watched watched = new Watched();
        weakToIt = new WeakReference<>(watched);
        weakToWhatItHolds = new WeakReference<>(watched.held);
        phantomToIt = new PhantomReference<>(watched, phantoms);
    }

    static PhantomReference<Object> makeSaved(ReferenceQueue<Object> queue) {
        return new PhantomReference<>(new Saved(), queue);
    }

    static PhantomReference<Object> makeQuiet(ReferenceQueue<Object> queue) {
        return new PhantomReference<>(new Quiet(), queue);
    }

    static void makeMany(int howMany) {
        for (int i = 0; i < howMany; i++) {
            new Finalized("one of many");
        }
    }

    static void makeAPair() {
        Paired one = new Paired();
        Paired other = new Paired();
        one.other = other;
        other.other = one;
    }

    static String thrownMakingHalf() {
        try {
            new HalfMade();
            return "nothing";
        } catch (IllegalStateException e) {
            return e.getMessage();
        }
    }

    static String thrownMakingNone() {
        try {
            new NeverMade(explode());
            return "nothing";
        } catch (IllegalStateException e) {
            return e.getMessage();
        }
    }

    static void whenEnabled() throws Exception {
        new Finalized("dropped");
        System.out.println("a dropped object is finalized: " + notedAfterAWhile("dropped with its own", 1));

        new Inherits();
        System.out.println("so is one of a subclass: " + notedAfterAWhile("of a subclass with its own", 1));

        makeWatched();
        String watched = "watched, its weak reference cleared: true, that to what it holds: true,"
                + " its phantom reference: false, what it holds: its own";
        System.out.println("its finalizer finds the weak references cleared, the phantom one not, and what it holds: "
                + notedAfterAWhile(watched, 1));
        System.out.println("it is gone at a collection after that: " + goneAfterAWhile(phantoms));

        // A reference object that only the object to be finalized refers to is kept with it,
        // referent and all: the collection that finds them finds them too late to clear it.
        new HoldsWeak();
        System.out.println("a weak reference that only the object itself holds is whole or cleared: "
                + notedAfterAWhile("a weak reference of its own is whole or cleared: true", 1));

        ReferenceQueue<Object> queue = new ReferenceQueue<>();
        PhantomReference<Object> toSaved = makeSaved(queue);
        System.out.println("an object its finalizer saves is finalized: " + notedAfterAWhile("saved with its own", 1));
        System.out.println("and stays: " + (saved != null) + ", " + !toSaved.refersTo(null));
        saved = null;
        System.out.println("dropped again it is gone: " + goneAfterAWhile(queue)
                + ", finalized no second time: " + (count("saved with its own") == 1));

        PhantomReference<Object> toQuiet = makeQuiet(queue);
        System.gc();
        System.out.println("one whose finalize() is overridden with nothing is gone at the first collection: "
                + (queue.remove(PATIENCE) == toQuiet) + ", finalized: " + (count("quiet with its own") > 0));

        System.out.println("a constructor that throws: " + thrownMakingHalf()
                + ", and its object is finalized: " + notedAfterAWhile("half made with its own", 1));

        new Throwing();
        System.out.println("a finalizer that throws is run: " + notedAfterAWhile("throwing with its own", 1));

        new Cloned().makeAnother();
        System.out.println("an object and its clone are finalized: " + notedAfterAWhile("cloned with its own", 2));

        makeAPair();
        System.out.println("two that refer to each other are finalized: "
                + notedAfterAWhile("one of a pair with its own", 2));

        makeMany(200);
        System.out.println("two hundred dropped objects are finalized: "
                + notedAfterAWhile("one of many with its own", 200));

        // What the constructor of was never called would be finalized with nothing in its fields.
        System.out.println("no constructor called: " + thrownMakingNone()
                + ", and the object is finalized: " + (count("null with null") > 0));
        System.out.println("nothing was finalized twice: " + (count("dropped with its own") == 1
                && count("half made with its own") == 1 && count("throwing with its own") == 1
                && count("cloned with its own") == 2 && count("one of many with its own") == 200));
    }

    static void whenDisabled() throws Exception {
        ReferenceQueue<Object> queue = new ReferenceQueue<>();
        PhantomReference<Object> toDropped = new PhantomReference<>(new Finalized("dropped"), queue);
        System.gc();
        System.out.println("with finalization disabled, a dropped object is gone at the first collection: "
                + (queue.remove(PATIENCE) == toDropped) + ", finalized: " + (count("dropped with its own") > 0));
    }

    public static void main(String[] args) throws Exception {
        if (args.length > 0 && args[0].equals("disabled")) {
            whenDisabled();
        } else {
            whenEnabled();
        }
    }
}

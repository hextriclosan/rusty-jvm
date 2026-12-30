package samples.jit;

/**
 * Objects that a loop makes, for the function that the code of the just-in-time compiler calls
 * for {@code new} of a class that is initialized. The program runs with a heap of eight
 * megabytes: it makes many times that in objects that are garbage at once, so the heap is
 * collected while the loop is in its code, with what the loop still holds in its frame alone.
 * Then it keeps every object it makes until there is no room, and gets an
 * {@code OutOfMemoryError}; and with those objects dropped it has room again. A class whose
 * initializer writes a line is first made an instance of when the loop has its code.
 */
public class ObjectsMadeByCompiledCodeExample {
    static class Node {
        final long number;
        final Node before;
        long more;
        long andMore;

        Node(long number, Node before) {
            this.number = number;
            this.before = before;
        }
    }

    static class Late {
        static {
            System.out.println("Late is initialized");
        }

        final int value = 7;
    }

    public static void main(String[] args) {
        System.out.println("garbage: " + garbage(600_000));
        System.out.println("held in the frame alone: " + heldInTheFrame(300_000));
        System.out.println("kept until there is no room: " + keptUntilThereIsNoRoom());
        System.out.println("room again: " + garbage(100_000));
        System.out.println("a class that is first used late: " + late(3) + " " + late(4000));
    }

    // every object is garbage when the next one is made
    static long garbage(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            Node node = new Node(i, null);
            sum += node.number;
        }
        return sum;
    }

    // nothing but a local of the frame holds the first object while the heap is collected
    static long heldInTheFrame(int count) {
        Node first = new Node(42, null);
        Node last = first;
        for (int i = 0; i < count; i++) {
            last = new Node(i, first);
        }
        return first.number + last.number + last.before.number;
    }

    static String keptUntilThereIsNoRoom() {
        Node last = null;
        long made = 0;
        try {
            while (true) {
                last = new Node(made, last);
                made++;
            }
        } catch (OutOfMemoryError e) {
            // the chain is dropped before anything else is made
            last = null;
            return e.getClass().getName() + ": " + e.getMessage() + ", after more than a thousand objects: "
                    + (made > 1000);
        }
    }

    // the class is not initialized when the loop gets its code, at the second call
    static int late(int rounds) {
        int sum = 0;
        for (int i = 0; i < rounds; i++) {
            if (i >= 1000) {
                sum += new Late().value;
            }
        }
        return sum;
    }
}

package samples.jit;

/**
 * Methods that ask the same object again and again: of `this`, of a local that is written between two
 * reads, of an object that is only just made, and while other objects are made and collected.
 */
public class ObjectsFoundOnceExample {
    static class Node {
        int value;
        long wide;
        Node next;

        Node(int value, Node next) {
            this.value = value;
            this.wide = value * 3L;
            this.next = next;
        }

        /** Many fields of `this`, over a loop and a call. */
        long sum(int rounds) {
            long sum = 0;
            for (int i = 0; i < rounds; i++) {
                value += i & 1;
                sum += value + wide;
                wide ^= sum;
                sum += large(i) + value;
            }
            return sum + value + wide;
        }

        /** Too large to be inside its caller, and it writes what the caller has read. */
        int large(int by) {
            int found = 0;
            for (int i = 0; i < 3; i++) {
                found += by ^ i;
            }
            value += found & 3;
            next = by % 5 == 0 ? null : this;
            return found;
        }

        /** Its argument is another one before the second read. */
        static int walk(Node node) {
            int sum = 0;
            while (node != null) {
                sum = sum * 31 + node.value;
                node = node.next;
                if (node != null) {
                    sum += node.value;
                }
            }
            return sum;
        }

        /** Small, with branches, and it writes its argument. */
        static int second(Node node, int otherwise) {
            if (node.next != null) {
                node = node.next;
            } else {
                otherwise += node.value;
            }
            return node.value + otherwise;
        }

        Node or(Node other) {
            return value > other.value ? this : other;
        }
    }

    /** What is below reads the text of an object of any class, of arrays among them. */
    static boolean same(Object one, Object other) {
        return one.equals(other);
    }

    /** One slot is a half of a `long`, then an `int`, then a reference. */
    static long slots(int of, Node node) {
        long result = 0;
        {
            long wide = (long) of << 33 | of;
            wide += node.wide;
            result += wide;
        }
        {
            int first = of + 1;
            int second = first * 2;
            first++;
            result ^= first + ((long) second << 32);
        }
        {
            Node first = node;
            Node second = node.next;
            result += first.value + (second == null ? 7 : second.wide);
            first = second;
            result += first == null ? 1 : first.value;
        }
        return result;
    }

    /** An object that a local alone has, while others are made and dropped. */
    static long kept(int rounds) {
        Node kept = new Node(1, null);
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            Node made = new Node(i, kept);
            made.value += kept.value;
            int[] dropped = new int[200];
            dropped[i % 200] = made.value;
            Node another = new Node(dropped[i % 200], made);
            sum += another.value + another.next.value + another.next.next.value + made.wide;
            if (i % 100 == 0) {
                kept = another;
                kept.next = null;
            }
        }
        return sum + kept.value;
    }

    static String thrown(Node node) {
        try {
            int value = node.value;
            node = node.next;
            return "no: " + (value + node.value);
        } catch (NullPointerException e) {
            return e.getStackTrace()[0].getMethodName();
        }
    }

    public static void main(String[] args) {
        Node list = null;
        for (int i = 0; i < 10; i++) {
            list = new Node(i * 7, list);
        }
        int walked = 0;
        long slots = 0;
        int same = 0;
        int[] array = {1};
        for (int i = 0; i < 8000; i++) {
            walked += Node.walk(list) + Node.second(list, i);
            slots = slots * 3 + slots(i, i % 3 == 0 ? list : list.next);
            walked ^= list.or(list.next).value + list.next.or(list).value;
            same += same(array, i % 2 == 0 ? array : list) ? 1 : 0;
            same += same(list, list) ? 2 : 0;
        }
        System.out.println("walked: " + walked);
        System.out.println("slots: " + slots);
        System.out.println("same: " + same);
        Node node = new Node(3, null);
        long sum = 0;
        for (int i = 0; i < 300; i++) {
            sum = sum * 5 + node.sum(i);
        }
        System.out.println("sum: " + sum + " " + node.value + " " + node.wide);
        System.out.println("kept: " + kept(20000));
        String thrown = "";
        for (int i = 0; i < 300; i++) {
            thrown = thrown(new Node(i, null)) + " " + thrown(null) + " " + thrown(list);
        }
        System.out.println("thrown: " + thrown);
    }
}

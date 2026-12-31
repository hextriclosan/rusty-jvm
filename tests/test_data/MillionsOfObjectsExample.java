package samples.gc;

/**
 * More objects alive at one time than the table of the heap has room for at first: some threads make
 * them at the same time, and each is read again when all are there, and once more when half are gone.
 */
public class MillionsOfObjectsExample {
    private static final int THREADS = 4;
    private static final int EACH = 400_000;

    static class Node {
        final int number;
        Node before;

        Node(int number, Node before) {
            this.number = number;
            this.before = before;
        }
    }

    static long sum(Node last) {
        long sum = 0;
        int count = 0;
        for (Node node = last; node != null; node = node.before) {
            sum += (long) node.number * (count & 7);
            count++;
        }
        return sum * 31 + count;
    }

    static Node make(int from, int count) {
        Node last = null;
        for (int i = 0; i < count; i++) {
            last = new Node(from + i, last);
        }
        return last;
    }

    public static void main(String[] args) throws InterruptedException {
        Node[] lists = new Node[THREADS];
        Thread[] threads = new Thread[THREADS];
        for (int t = 0; t < THREADS; t++) {
            int number = t;
            threads[t] = new Thread(() -> lists[number] = make(number * EACH, EACH));
            threads[t].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        for (Node list : lists) {
            System.out.println("a list: " + sum(list));
        }
        lists[1] = null;
        lists[3] = null;
        System.gc();
        lists[1] = make(7, EACH);
        System.out.println("after a collection: " + sum(lists[0]) + " " + sum(lists[1]) + " " + sum(lists[2]));
    }
}

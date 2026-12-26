package samples.performance;

import java.util.Arrays;
import java.util.HashMap;

/**
 * The works of the performance tests: each a loop around one thing a program does, a number of
 * rounds of it.
 *
 * <p>With a work and a number of rounds for arguments, it does that many rounds of the work,
 * after one round that loads the classes the work needs and finds what its instructions mean.
 * The tests take the time of a run of some rounds and of a run of none, and what one round
 * takes from the two. With no arguments, it does a few rounds of every work and prints what each
 * comes to, for the tests to compare with the reference JVM.
 */
public class PerformanceWorks {
    static final String[] WORKS = {
        "loop", "field", "static", "array", "call", "virtual", "new", "fib", "sort", "map", "string"
    };

    static class Point {
        int x, y;

        Point(int x, int y) {
            this.x = x;
            this.y = y;
        }
    }

    interface Shape {
        int area(int side);
    }

    static class Square implements Shape {
        public int area(int side) {
            return side * side;
        }
    }

    static class Line implements Shape {
        public int area(int side) {
            return side;
        }
    }

    static int counter;

    /** What holds the object the "new" work made last, so that no VM can do without making it. */
    static Point kept;

    static int add(int a, int b) {
        return a + b;
    }

    static int fib(int n) {
        return n < 2 ? n : fib(n - 1) + fib(n - 2);
    }

    static long run(String work, int rounds) {
        long s = 0;
        switch (work) {
            case "start":
                // nothing: the time of this work is that of the whole run
                break;
            case "loop":
                for (int i = 0; i < rounds; i++) {
                    s += i;
                }
                break;
            case "field": {
                Point p = new Point(1, 2);
                for (int i = 0; i < rounds; i++) {
                    p.y = p.x + i;
                    s += p.y;
                }
                break;
            }
            case "static":
                counter = 0;
                for (int i = 0; i < rounds; i++) {
                    counter += i;
                    s += counter;
                }
                break;
            case "array": {
                int[] a = new int[1024];
                for (int i = 0; i < rounds; i++) {
                    a[i & 1023] = i;
                    s += a[(i + 7) & 1023];
                }
                break;
            }
            case "call":
                for (int i = 0; i < rounds; i++) {
                    s += add(i, 1);
                }
                break;
            case "virtual": {
                Shape[] shapes = {new Square(), new Line()};
                for (int i = 0; i < rounds; i++) {
                    s += shapes[i & 1].area(i & 15);
                }
                break;
            }
            case "new":
                for (int i = 0; i < rounds; i++) {
                    kept = new Point(i, 1);
                    s += kept.y;
                }
                break;
            case "fib":
                for (int i = 0; i < rounds; i++) {
                    s += fib(15);
                }
                break;
            case "sort": {
                int[] a = new int[256];
                for (int i = 0; i < rounds; i++) {
                    int x = i;
                    for (int j = 0; j < a.length; j++) {
                        x = x * 1103515245 + 12345;
                        a[j] = x >>> 8;
                    }
                    Arrays.sort(a);
                    s += a[0];
                }
                break;
            }
            case "map": {
                HashMap<Integer, Integer> map = new HashMap<>();
                for (int i = 0; i < rounds; i++) {
                    map.put(i & 1023, i);
                    s += map.get(i & 511);
                }
                break;
            }
            case "string": {
                StringBuilder sb = new StringBuilder();
                for (int i = 0; i < rounds; i++) {
                    sb.setLength(0);
                    sb.append(i).append('x');
                    s += sb.length();
                }
                break;
            }
            default:
                throw new IllegalArgumentException(work);
        }
        return s;
    }

    public static void main(String[] args) {
        if (args.length == 0) {
            for (String work : WORKS) {
                System.out.println(work + ": " + run(work, 100));
            }
            return;
        }
        String work = args[0];
        int rounds = Integer.parseInt(args[1]);
        run(work, 1);
        System.out.println(work + " " + rounds + ": " + run(work, rounds));
    }
}

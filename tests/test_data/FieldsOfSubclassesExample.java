package samples.fields.subclasses;

/**
 * One instruction that reads or writes a field meets instances of many classes: of the class it
 * names and of those below it, some of which declare a field of the same name again. It means the
 * same field in each. The methods here are run on a Parent, a Child and a GrandChild in turn, and
 * often, so that whatever the VM remembers of an instruction is put to the test.
 */
public class FieldsOfSubclassesExample {
    static class Parent {
        int count = 1;
        long stamp = 10;
        String name = "parent";
        double ratio = 0.5;
        boolean live = true;
        Object held = 'p';
    }

    static class Child extends Parent {
        String name = "child";
        long more = 20;
    }

    static class GrandChild extends Child {
        int count = 3;
        String name = "grandchild";
        short small = 7;
        float part = 1.5f;
    }

    /** What the fields of Parent hold, whichever class the object is of. */
    static String asParent(Parent p) {
        return p.count + " " + p.stamp + " " + p.name + " " + p.ratio + " " + p.live + " " + p.held;
    }

    /** What a Child has besides, and what it inherits, read as a Child's. */
    static String asChild(Child c) {
        return c.name + " " + c.more + " " + c.count + " " + c.stamp;
    }

    static String asGrandChild(GrandChild g) {
        return g.name + " " + g.count + " " + g.small + " " + g.part + " " + g.more + " " + g.live;
    }

    /** Writes the fields of Parent. */
    static void change(Parent p, int by) {
        p.count += by;
        p.stamp -= by * 5_000_000_000L;
        p.name = p.name + by;
        p.ratio *= 2;
        p.live = !p.live;
        p.held = by;
    }

    static void changeChild(Child c, int by) {
        c.name = c.name + "+" + by;
        c.more += by;
    }

    static void changeGrandChild(GrandChild g, int by) {
        g.count *= 10;
        g.small += (short) by;
        g.part += by;
        g.name = g.name.toUpperCase();
    }

    static long sumOf(Parent p) {
        return p.count + p.stamp;
    }

    public static void main(String[] args) {
        Parent[] all = {new Parent(), new Child(), new GrandChild()};
        for (int round = 1; round <= 2; round++) {
            for (Parent p : all) {
                System.out.println(p.getClass().getSimpleName() + " as a Parent: " + asParent(p));
                if (p instanceof Child c) {
                    System.out.println(p.getClass().getSimpleName() + " as a Child: " + asChild(c));
                }
                if (p instanceof GrandChild g) {
                    System.out.println("GrandChild as itself: " + asGrandChild(g));
                }
                change(p, round);
                if (p instanceof Child c) {
                    changeChild(c, round);
                }
                if (p instanceof GrandChild g) {
                    changeGrandChild(g, round);
                }
            }
        }
        for (Parent p : all) {
            System.out.println(p.getClass().getSimpleName() + " in the end: " + asParent(p));
        }
        System.out.println("GrandChild in the end: " + asChild((Child) all[2]) + " | "
                + asGrandChild((GrandChild) all[2]));

        // the same instructions, a few thousand times over, by turns
        long sum = 0;
        for (int i = 0; i < 3000; i++) {
            Parent p = all[i % 3];
            p.count++;
            p.stamp += i;
            sum += sumOf(p);
        }
        System.out.println("summed over three thousand rounds: " + sum);

        try {
            Parent none = args.length > 100 ? all[0] : null;
            System.out.println(asParent(none));
        } catch (NullPointerException e) {
            System.out.println("of no object: NullPointerException");
        }
        try {
            Parent none = args.length > 100 ? all[0] : null;
            change(none, 1);
        } catch (NullPointerException e) {
            System.out.println("into no object: NullPointerException");
        }
    }
}

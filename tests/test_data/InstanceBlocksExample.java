package samples.javacore.instanceblocks;

import java.util.ArrayList;
import java.util.List;

/**
 * Instances of classes with no field, with a field of every type and with fields of several
 * classes: the fields of an instance lie in one block with what describes it, each has its own
 * word, and nothing of an instance is part of another.
 */
public class InstanceBlocksExample {
    static class Empty {
    }

    static class EveryType implements Cloneable {
        boolean flag;
        byte tiny;
        char letter;
        short small;
        int number;
        float ratio;
        long big;
        double precise;
        Object held;
        int[] array;

        @Override
        public EveryType clone() throws CloneNotSupportedException {
            return (EveryType) super.clone();
        }
    }

    static class Base {
        int id;
        long stamp;
        String name = "base";
    }

    static class Middle extends Base {
        int id = 2;
        double weight;
        Object name = "middle";
    }

    static class Leaf extends Middle {
        long id = 3;
        short last;
    }

    static class Wide {
        long f00, f01, f02, f03, f04, f05, f06, f07, f08, f09;
        int f10, f11, f12, f13, f14, f15, f16, f17, f18, f19;
        Object f20, f21, f22, f23, f24, f25, f26, f27, f28, f29;
        double f30, f31, f32, f33, f34, f35, f36, f37, f38, f39;
    }

    public static void main(String[] args) throws Exception {
        everyType();
        fieldsOfSeveralClasses();
        manyFields();
        oneAfterTheOther();
        copies();
        heldThroughCollections();
    }

    static void everyType() {
        EveryType zero = new EveryType();
        System.out.println("a new instance has every field at zero: " + zero.flag + " "
                + zero.tiny + " " + (int) zero.letter + " " + zero.small + " " + zero.number
                + " " + zero.ratio + " " + zero.big + " " + zero.precise + " " + zero.held + " "
                + zero.array);

        EveryType low = new EveryType();
        low.flag = true;
        low.tiny = Byte.MIN_VALUE;
        low.letter = Character.MAX_VALUE;
        low.small = Short.MIN_VALUE;
        low.number = Integer.MIN_VALUE;
        low.ratio = -Float.MAX_VALUE;
        low.big = Long.MIN_VALUE;
        low.precise = -Double.MAX_VALUE;
        low.held = "held";
        low.array = new int[] {1, 2};
        EveryType high = new EveryType();
        high.tiny = Byte.MAX_VALUE;
        high.small = Short.MAX_VALUE;
        high.number = Integer.MAX_VALUE;
        high.ratio = Float.MIN_VALUE;
        high.big = Long.MAX_VALUE;
        high.precise = Double.MIN_VALUE;
        System.out.println("a field of every type holds the least of it: " + low.flag + " "
                + low.tiny + " " + (int) low.letter + " " + low.small + " " + low.number + " "
                + low.ratio + " " + low.big + " " + low.precise + " " + low.held + " "
                + low.array.length);
        System.out.println("and the most of it: " + high.flag + " " + high.tiny + " "
                + (int) high.letter + " " + high.small + " " + high.number + " " + high.ratio
                + " " + high.big + " " + high.precise + " " + high.held + " " + high.array);

        // each field is written, and the others stay as they were
        EveryType one = new EveryType();
        StringBuilder untouched = new StringBuilder();
        one.big = -1;
        untouched.append(one.number).append(one.precise).append(one.ratio).append(' ');
        one.number = -1;
        untouched.append(one.small).append(one.tiny).append((int) one.letter).append(' ');
        one.precise = -1;
        untouched.append(one.big).append(one.held).append(one.flag).append(' ');
        one.tiny = -1;
        one.letter = 'x';
        one.small = -1;
        untouched.append(one.number).append(one.big).append(one.precise).append(one.ratio);
        System.out.println("a field written leaves the others as they were: " + untouched);
    }

    static void fieldsOfSeveralClasses() {
        Leaf leaf = new Leaf();
        leaf.last = 7;
        leaf.stamp = 1L << 40;
        leaf.weight = 2.5;
        ((Base) leaf).id = 1;
        Middle asMiddle = leaf;
        Base asBase = leaf;
        System.out.println("fields of the same name, each of its class: " + asBase.id + " "
                + asMiddle.id + " " + leaf.id + ", " + asBase.name + " " + asMiddle.name + ", "
                + leaf.stamp + " " + leaf.weight + " " + leaf.last);
        asMiddle.id = 20;
        leaf.id = 30;
        asMiddle.name = 5;
        System.out.println("and each written by its class: " + asBase.id + " " + asMiddle.id
                + " " + leaf.id + ", " + asBase.name + " " + asMiddle.name + ", "
                + new Middle().id + " " + new Base().id + " " + new Leaf().name);
    }

    static void manyFields() {
        Wide wide = new Wide();
        wide.f00 = 1;
        wide.f09 = -9;
        wide.f10 = 10;
        wide.f19 = -19;
        wide.f20 = "twenty";
        wide.f29 = wide;
        wide.f30 = 30.5;
        wide.f39 = -39.5;
        long zeros = wide.f01 + wide.f02 + wide.f03 + wide.f04 + wide.f05 + wide.f06 + wide.f07
                + wide.f08 + wide.f11 + wide.f12 + wide.f13 + wide.f14 + wide.f15 + wide.f16
                + wide.f17 + wide.f18 + (long) (wide.f31 + wide.f32 + wide.f33 + wide.f34
                + wide.f35 + wide.f36 + wide.f37 + wide.f38);
        boolean nulls = wide.f21 == null && wide.f22 == null && wide.f23 == null
                && wide.f24 == null && wide.f25 == null && wide.f26 == null && wide.f27 == null
                && wide.f28 == null;
        System.out.println("forty fields, the first and the last of each ten written: "
                + wide.f00 + " " + wide.f09 + " " + wide.f10 + " " + wide.f19 + " " + wide.f20
                + " " + (wide.f29 == wide) + " " + wide.f30 + " " + wide.f39 + ", the rest "
                + zeros + " " + nulls);
    }

    /** Instances of four classes made one after the other, each written to its last field. */
    static void oneAfterTheOther() {
        List<Object> made = new ArrayList<>();
        for (int i = 0; i < 400; i++) {
            switch (i % 4) {
                case 0: {
                    made.add(new Empty());
                    break;
                }
                case 1: {
                    EveryType every = new EveryType();
                    every.array = new int[] {i};
                    every.big = i;
                    made.add(every);
                    break;
                }
                case 2: {
                    Leaf leaf = new Leaf();
                    leaf.last = (short) i;
                    ((Base) leaf).id = -i;
                    made.add(leaf);
                    break;
                }
                default: {
                    Wide wide = new Wide();
                    wide.f39 = i;
                    wide.f00 = -i;
                    made.add(wide);
                    break;
                }
            }
        }
        long sum = 0;
        int right = 0;
        for (int i = 0; i < made.size(); i++) {
            Object object = made.get(i);
            if (object instanceof Empty) {
                right++;
            } else if (object instanceof EveryType) {
                EveryType every = (EveryType) object;
                right += every.array[0] == i && every.big == i && every.number == 0 ? 1 : 0;
                sum += every.big;
            } else if (object instanceof Leaf) {
                Leaf leaf = (Leaf) object;
                right += leaf.last == i && ((Base) leaf).id == -i && leaf.id == 3 ? 1 : 0;
                sum += leaf.last;
            } else {
                Wide wide = (Wide) object;
                right += wide.f39 == i && wide.f00 == -i && wide.f20 == null ? 1 : 0;
                sum += (long) wide.f39;
            }
        }
        System.out.println("four hundred instances of four classes, one after the other: "
                + right + " as they were written, " + sum);
    }

    static void copies() throws Exception {
        EveryType every = new EveryType();
        every.big = 1L << 50;
        every.letter = 'q';
        every.array = new int[] {4, 5};
        EveryType copied = every.clone();
        copied.big = 7;
        copied.array[0] = 40;
        System.out.println("a copy has the fields of what it copies, and is its own: "
                + every.big + " " + copied.big + " " + copied.letter + " " + every.array[0]
                + " " + (copied.array == every.array) + " " + (copied != every) + " "
                + (copied.getClass() == every.getClass()));
    }

    static void heldThroughCollections() {
        List<Wide> held = new ArrayList<>();
        for (int round = 0; round < 8; round++) {
            for (int i = 0; i < 300; i++) {
                Wide wide = new Wide();
                wide.f00 = i;
                wide.f39 = round;
                wide.f29 = new Leaf();
                new EveryType().big = i;
                if (i % 30 == round) {
                    held.add(wide);
                }
            }
            System.gc();
        }
        long sum = 0;
        for (Wide wide : held) {
            sum += wide.f00 + (long) wide.f39 * 1000 + ((Leaf) wide.f29).id + wide.f10;
        }
        System.out.println("instances held while the ones around them were collected: "
                + held.size() + " " + sum);
    }
}

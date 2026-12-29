package samples.jit;

/**
 * Switches, {@code iinc} and the instructions that take a local by two bytes, for the machine
 * code that the just-in-time compiler makes of them: a switch by a table and one by pairs of
 * a key and a place, with keys below zero, a switch on a string, a switch in a loop, a method
 * with more than 255 locals, a count by more than a byte holds, and branches on {@code null}.
 */
public class SwitchesAndWideFormsExample {
    public static void main(String[] args) {
        StringBuilder byTable = new StringBuilder();
        for (int key = -1; key <= 5; key++) {
            byTable.append(byATable(key)).append(' ');
        }
        System.out.println("by a table: " + byTable.toString().trim());
        StringBuilder byPairs = new StringBuilder();
        for (int key : new int[] {Integer.MIN_VALUE, -1000, -1, 0, 7, 1000000, Integer.MAX_VALUE, 8}) {
            byPairs.append(byPairs(key)).append(' ');
        }
        System.out.println("by pairs: " + byPairs.toString().trim());
        System.out.println("on a string: " + onAString("one") + " " + onAString("two") + " " + onAString("many"));
        System.out.println("in a loop: " + inALoop(20));
        System.out.println("counts: " + counts(100));
        System.out.println("many locals: " + manyLocals(3, 2.5f, 1.5, "wide"));
        System.out.println("null or not: " + nullOrNot(null) + " " + nullOrNot("text"));
    }

    static String byATable(int key) {
        switch (key) {
            case 0:
                return "zero";
            case 1:
                return "one";
            case 2:
                return "two";
            case 3:
            case 4:
                return "more";
            default:
                return "other";
        }
    }

    static int byPairs(int key) {
        switch (key) {
            case Integer.MIN_VALUE:
                return 1;
            case -1000:
                return 2;
            case -1:
                return 3;
            case 7:
                return 4;
            case 1000000:
                return 5;
            case Integer.MAX_VALUE:
                return 6;
            default:
                return 0;
        }
    }

    static int onAString(String key) {
        switch (key) {
            case "one":
                return 1;
            case "two":
                return 2;
            default:
                return -1;
        }
    }

    static int inALoop(int rounds) {
        int odd = 0;
        int byThree = 0;
        int others = 0;
        for (int i = 0; i < rounds; i++) {
            switch (i % 6) {
                case 1:
                case 5:
                    odd++;
                    continue;
                case 3:
                    odd++;
                    byThree++;
                    break;
                case 0:
                    byThree++;
                    break;
                default:
                    others++;
            }
        }
        return odd * 10000 + byThree * 100 + others;
    }

    static int counts(int rounds) {
        int byOne = 0;
        int byMany = 0;
        int down = 0;
        for (int i = 0; i < rounds; i++) {
            byOne++;
            byMany += 1000;
            down -= 300;
        }
        return byOne + byMany + down;
    }

    static String manyLocals(int count, float broken, double wide, String text) {
        // 125 locals of two slots: those after them are past the local 255
        long l0 = 0L, l1 = 1L, l2 = 2L, l3 = 3L, l4 = 4L;
        long l5 = 5L, l6 = 6L, l7 = 7L, l8 = 8L, l9 = 9L;
        long l10 = 10L, l11 = 11L, l12 = 12L, l13 = 13L, l14 = 14L;
        long l15 = 15L, l16 = 16L, l17 = 17L, l18 = 18L, l19 = 19L;
        long l20 = 20L, l21 = 21L, l22 = 22L, l23 = 23L, l24 = 24L;
        long l25 = 25L, l26 = 26L, l27 = 27L, l28 = 28L, l29 = 29L;
        long l30 = 30L, l31 = 31L, l32 = 32L, l33 = 33L, l34 = 34L;
        long l35 = 35L, l36 = 36L, l37 = 37L, l38 = 38L, l39 = 39L;
        long l40 = 40L, l41 = 41L, l42 = 42L, l43 = 43L, l44 = 44L;
        long l45 = 45L, l46 = 46L, l47 = 47L, l48 = 48L, l49 = 49L;
        long l50 = 50L, l51 = 51L, l52 = 52L, l53 = 53L, l54 = 54L;
        long l55 = 55L, l56 = 56L, l57 = 57L, l58 = 58L, l59 = 59L;
        long l60 = 60L, l61 = 61L, l62 = 62L, l63 = 63L, l64 = 64L;
        long l65 = 65L, l66 = 66L, l67 = 67L, l68 = 68L, l69 = 69L;
        long l70 = 70L, l71 = 71L, l72 = 72L, l73 = 73L, l74 = 74L;
        long l75 = 75L, l76 = 76L, l77 = 77L, l78 = 78L, l79 = 79L;
        long l80 = 80L, l81 = 81L, l82 = 82L, l83 = 83L, l84 = 84L;
        long l85 = 85L, l86 = 86L, l87 = 87L, l88 = 88L, l89 = 89L;
        long l90 = 90L, l91 = 91L, l92 = 92L, l93 = 93L, l94 = 94L;
        long l95 = 95L, l96 = 96L, l97 = 97L, l98 = 98L, l99 = 99L;
        long l100 = 100L, l101 = 101L, l102 = 102L, l103 = 103L, l104 = 104L;
        long l105 = 105L, l106 = 106L, l107 = 107L, l108 = 108L, l109 = 109L;
        long l110 = 110L, l111 = 111L, l112 = 112L, l113 = 113L, l114 = 114L;
        long l115 = 115L, l116 = 116L, l117 = 117L, l118 = 118L, l119 = 119L;
        long l120 = 120L, l121 = 121L, l122 = 122L, l123 = 123L, l124 = 124L;
        int number = count;
        float single = broken;
        double twice = wide;
        long large = l124;
        String name = text;
        number += 5;
        number += 1000;
        long total = 0;
        total = total + l0 + l5 + l10 + l15 + l20;
        total = total + l25 + l30 + l35 + l40 + l45;
        total = total + l50 + l55 + l60 + l65 + l70;
        total = total + l75 + l80 + l85 + l90 + l95;
        total = total + l100 + l105 + l110 + l115 + l120;
        return number + " " + single + " " + twice + " " + large + " " + name + " " + total;
    }

    static String nullOrNot(Object object) {
        String first = "nothing";
        if (object != null) {
            first = "something";
        }
        String second = "something";
        if (object == null) {
            second = "nothing";
        }
        return first + "/" + second;
    }
}

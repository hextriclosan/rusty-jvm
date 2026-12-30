package samples.staticfield.implementedinterface;

/**
 * A class has the static fields of the interfaces that it implements. Each field below gets
 * its value from a method, so javac leaves the read to the VM, and names in it the class that
 * the source names: the VM finds the field in an interface of that class.
 */
public class StaticFieldOfImplementedInterfaceExample {
    public static void main(String[] args) {
        // the interface that the class implements has the field
        System.out.println("of its interface: " + Circle.SIDES[0]);
        // the interface above that one has it
        System.out.println("of the interface above its interface: " + Square.UNIT);
        // the second interface that the class names has it
        System.out.println("of its second interface: " + Square.SIDES[1]);
        // the class above implements the interface
        System.out.println("of the interface of the class above: " + Cube.SIDES[2]);
        System.out.println("of the interface above that: " + Cube.UNIT);
        // a class above has the field, and the interfaces of the class do not
        System.out.println("of the class above, past an interface: " + Cube.FACES);
        // a method of the class reads the field by its plain name
        System.out.println("by its plain name: " + new Circle().sides() + " and " + new Cube().unit());
        // one object, whichever class the read names
        System.out.println("one field: " + (Circle.SIDES == Cube.SIDES) + " " + (Square.UNIT == Cube.UNIT));

        // the read initializes the interface that declares the field, and not the class
        System.out.println("reads the field of Loud by Quiet:");
        System.out.println(Quiet.GREETING);
        System.out.println("makes a Quiet:");
        new Quiet();
    }

    static int[] sides() {
        return new int[] {0, 4, 6};
    }

    static String text(String value) {
        return new String(value);
    }

    static String said(String who, String value) {
        System.out.println("  " + who + " is initialized");
        return value;
    }
}

interface Measured {
    String UNIT = StaticFieldOfImplementedInterfaceExample.text("cm");
}

interface Shape extends Measured {
    int[] SIDES = StaticFieldOfImplementedInterfaceExample.sides();
}

interface Named {
    String name();
}

class Circle implements Shape {
    int sides() {
        return SIDES[0];
    }
}

class Square implements Named, Shape {
    static int FACES = Integer.parseInt("1");

    public String name() {
        return "square";
    }
}

class Cube extends Square implements Named {
    String unit() {
        return UNIT;
    }
}

interface Loud {
    String GREETING = StaticFieldOfImplementedInterfaceExample.said("Loud", "hello");
}

class Quiet implements Loud {
    static String OWN = StaticFieldOfImplementedInterfaceExample.said("Quiet", "own");
}

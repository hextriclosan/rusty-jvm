package samples.methodhandles.unreflect;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandleInfo;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.VarHandle;
import java.lang.reflect.Field;

/**
 * Method handles and a var handle that are made of a reflected field: a getter and a setter
 * of a field of an object, of a static field, of a private field that holds a reference,
 * and of a field of another class; what such a handle tells of itself; a setter of a final
 * field, which is refused; and a var handle of a field.
 */
public class UnreflectedFieldsExample {
    static int counter = 5;
    static final String FIXED = "fixed";
    long amount = 7;
    private Object kept = "first";

    static class Point {
        public int x = 3;
        public final int y = 4;
    }

    public static void main(String[] args) throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        UnreflectedFieldsExample object = new UnreflectedFieldsExample();

        Field amount = UnreflectedFieldsExample.class.getDeclaredField("amount");
        MethodHandle getAmount = lookup.unreflectGetter(amount);
        MethodHandle setAmount = lookup.unreflectSetter(amount);
        setAmount.invoke(object, 42L);
        System.out.println("of an object: " + (long) getAmount.invoke(object) + " " + object.amount
                + " " + getAmount.type() + " " + setAmount.type());

        Field counterField = UnreflectedFieldsExample.class.getDeclaredField("counter");
        MethodHandle getCounter = lookup.unreflectGetter(counterField);
        MethodHandle setCounter = lookup.unreflectSetter(counterField);
        setCounter.invoke((int) getCounter.invoke() + 10);
        System.out.println("static: " + (int) getCounter.invoke() + " " + counter
                + " " + getCounter.type() + " " + setCounter.type());

        Field keptField = UnreflectedFieldsExample.class.getDeclaredField("kept");
        MethodHandle getKept = lookup.unreflectGetter(keptField);
        MethodHandle setKept = lookup.unreflectSetter(keptField);
        Object before = getKept.invoke(object);
        setKept.invoke(object, (Object) "second");
        System.out.println("private: " + before + " " + getKept.invoke(object) + " " + getKept.type());

        Point point = new Point();
        Field x = Point.class.getDeclaredField("x");
        lookup.unreflectSetter(x).invoke(point, 30);
        System.out.println("of another class: " + (int) lookup.unreflectGetter(x).invoke(point));

        // what a handle tells of itself
        for (MethodHandle handle : new MethodHandle[] {getAmount, setAmount, getCounter, setCounter}) {
            MethodHandleInfo info = lookup.revealDirect(handle);
            System.out.println("info: " + MethodHandleInfo.referenceKindToString(info.getReferenceKind())
                    + " " + info.getDeclaringClass().getSimpleName() + "." + info.getName()
                    + " " + info.getMethodType());
        }

        // a final field can be read, and not written
        Field fixed = UnreflectedFieldsExample.class.getDeclaredField("FIXED");
        System.out.println("final: " + lookup.unreflectGetter(fixed).invoke());
        Field y = Point.class.getDeclaredField("y");
        for (Field ofAFinal : new Field[] {fixed, y}) {
            try {
                lookup.unreflectSetter(ofAFinal);
                System.out.println("a setter of a final field");
            } catch (IllegalAccessException e) {
                System.out.println("no setter: " + e.getClass().getName());
            }
        }

        VarHandle ofAmount = lookup.unreflectVarHandle(amount);
        long was = (long) ofAmount.getAndAdd(object, 8L);
        System.out.println("var handle: " + was + " " + (long) ofAmount.get(object)
                + " " + ofAmount.varType() + " " + ofAmount.coordinateTypes());
        VarHandle ofCounter = lookup.unreflectVarHandle(counterField);
        ofCounter.set(100);
        System.out.println("static var handle: " + (int) ofCounter.get() + " " + counter);
    }
}

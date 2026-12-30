package samples.reflection.records;

import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;
import java.lang.reflect.RecordComponent;
import java.util.Arrays;
import java.util.List;
import java.util.Map;

public class RecordComponentsExample {
    public static void main(String[] args) throws Exception {
        show(new Point(3, 4L));
        show(new Named<>("a name", List.of("x", "y"), Map.of(1, new int[]{5}), new String[][]{{"z"}}));
        show(new Empty());
        show(new Checked(-7));

        System.out.println("a class: " + Arrays.toString(Object.class.getRecordComponents()));
        System.out.println("an enum: " + Arrays.toString(ElementType.class.getRecordComponents()));
        System.out.println("an array of records: " + Arrays.toString(Point[].class.getRecordComponents()));

        RecordComponent[] first = Point.class.getRecordComponents();
        RecordComponent[] second = Point.class.getRecordComponents();
        System.out.println("a new array each time: " + (first != second));

        canonicalConstructor();
    }

    private static void show(Record value) throws Exception {
        Class<?> type = value.getClass();
        RecordComponent[] components = type.getRecordComponents();
        System.out.println(type.getSimpleName() + ": " + components.length);
        for (RecordComponent component : components) {
            System.out.println("  " + component);
            System.out.println("    type: " + component.getType() + ", generic: " + component.getGenericType()
                    + ", signature: " + component.getGenericSignature());
            System.out.println("    declared by: " + component.getDeclaringRecord());
            System.out.println("    accessor: " + component.getAccessor());
            component.getAccessor().setAccessible(true);
            Object got = component.getAccessor().invoke(value);
            System.out.println("    value: " + (got.getClass().isArray() || got instanceof Map ? "-" : got));
            System.out.println("    annotations: " + Arrays.toString(component.getAnnotations()));
            Label label = component.getAnnotation(Label.class);
            System.out.println("    label: " + (label == null ? null : label.value() + " " + label.order()));
            System.out.println("    annotations of the type: "
                    + Arrays.toString(component.getAnnotatedType().getAnnotations()));
        }
    }

    /** The way a library makes a record: by the types of its components. */
    private static void canonicalConstructor() throws Exception {
        Class<?>[] types = Arrays.stream(Point.class.getRecordComponents())
                .map(RecordComponent::getType)
                .toArray(Class<?>[]::new);
        System.out.println(Point.class.getDeclaredConstructor(types).newInstance(8, 9L));
    }

    @Retention(RetentionPolicy.RUNTIME)
    @Target(ElementType.RECORD_COMPONENT)
    @interface Label {
        String value();

        int order() default 1;
    }

    @Retention(RetentionPolicy.RUNTIME)
    @Target(ElementType.TYPE_USE)
    @interface Checkable {
    }

    record Point(int x, long y) {
    }

    record Named<T extends Comparable<T>>(
            @Label("the name") T name,
            @Label(value = "the list", order = 2) List<? super T> list,
            Map<Integer, int[]> map,
            String[][] array) {
    }

    record Empty() {
    }

    record Checked(@Checkable Integer value) {
        /** An accessor that the record declares itself. */
        public Integer value() {
            return Math.abs(value);
        }

        /** Not an accessor: it has a parameter. */
        public Integer value(int ignored) {
            return ignored;
        }
    }
}

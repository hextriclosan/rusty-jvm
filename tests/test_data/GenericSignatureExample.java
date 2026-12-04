package samples.reflection.trivial.genericsignature;

import java.io.Serializable;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.TypeVariable;
import java.util.AbstractList;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.function.Function;

public class GenericSignatureExample {
    public static void main(String[] args) throws Exception {
        print(Box.class);
        print(Box.Item.class);
        // without generics in the declaration there is no signature, and the raw types are reported
        print(Plain.class);
        print(int.class);
        print(String[].class);

        print(Box.class.getDeclaredField("values"));
        print(Box.class.getDeclaredField("array"));
        print(Box.Item.class.getDeclaredField("value"));
        print(Plain.class.getDeclaredField("name"));

        Constructor<?> constructor = Box.class.getDeclaredConstructor(Comparable.class, List.class);
        System.out.println("Constructor: " + constructor.toGenericString());
        System.out.println("  type parameters: " + Arrays.toString(constructor.getTypeParameters()));
        System.out.println("  generic parameter types: " + Arrays.toString(constructor.getGenericParameterTypes()));
        System.out.println("  generic exception types: " + Arrays.toString(constructor.getGenericExceptionTypes()));

        print(Box.class.getDeclaredMethod("convert", Function.class, Comparable[].class));
        print(Plain.class.getDeclaredMethod("rename", String.class));
    }

    private static void print(Class<?> clazz) {
        System.out.println("Class: " + clazz.toGenericString());
        for (TypeVariable<?> typeParameter : clazz.getTypeParameters()) {
            System.out.println("  bounds of " + typeParameter + ": " + Arrays.toString(typeParameter.getBounds()));
        }
        System.out.println("  generic superclass: " + clazz.getGenericSuperclass());
        System.out.println("  generic interfaces: " + Arrays.toString(clazz.getGenericInterfaces()));
    }

    private static void print(Field field) {
        System.out.println("Field: " + field.toGenericString());
        System.out.println("  generic type: " + field.getGenericType());
    }

    private static void print(Method method) {
        System.out.println("Method: " + method.toGenericString());
        System.out.println("  type parameters: " + Arrays.toString(method.getTypeParameters()));
        System.out.println("  generic parameter types: " + Arrays.toString(method.getGenericParameterTypes()));
        System.out.println("  generic return type: " + method.getGenericReturnType());
        System.out.println("  generic exception types: " + Arrays.toString(method.getGenericExceptionTypes()));
    }
}

abstract class Box<T extends Comparable<T> & Serializable, E extends Exception> extends AbstractList<T>
        implements Comparable<Box<T, E>>, Serializable {
    Map<String, ? super T> values;
    T[] array;

    <V> Box(T first, List<? extends V> rest) throws E {
    }

    <R extends Number> List<R> convert(Function<? super T, ? extends R> function, T[] source) throws E {
        return null;
    }

    class Item implements Comparable<Box<T, E>.Item> {
        T value;

        @Override
        public int compareTo(Box<T, E>.Item other) {
            return 0;
        }
    }
}

class Plain {
    String name;

    String rename(String name) {
        return name;
    }
}

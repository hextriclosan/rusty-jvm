package samples.reflection.hiddenclass;

import java.io.PrintStream;
import java.lang.classfile.ClassFile;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.DynamicConstantDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodHandles.Lookup;
import java.lang.invoke.MethodType;
import java.lang.reflect.Array;
import java.util.List;

/**
 * Classes that a program defines while it runs: a hidden class with its name, its data and its
 * nest, and a class that is not hidden.
 */
public class HiddenClassExample {
    public interface Shape {
        int area();
    }

    private static class Holder {
        private static int secret() {
            return 7;
        }
    }

    private static final ClassDesc SHAPE = ClassDesc.ofDescriptor(Shape.class.descriptorString());
    private static final String PACKAGE = HiddenClassExample.class.getPackageName();

    public static void main(String[] args) throws Throwable {
        Lookup lookup = MethodHandles.lookup();
        withClassData(lookup);
        names(lookup);
        initialized(lookup);
        notHidden(lookup);
        ofTheJdk();
    }

    private static void withClassData(Lookup lookup) throws Throwable {
        Shape data = () -> 35;
        Lookup generated = lookup.defineHiddenClassWithClassData(
                generate("Generated", true), data, false, Lookup.ClassOption.NESTMATE);
        System.out.println("Defined, and not initialized");
        Class<?> hidden = generated.lookupClass();
        Shape shape = (Shape) generated.findConstructor(hidden, MethodType.methodType(void.class)).invoke();
        System.out.println("Area with the class data and a private method of the nest: " + shape.area());
        System.out.println("The class data is the object: "
                + (MethodHandles.classData(generated, "_", Shape.class) == data));
        System.out.println("The class data of a class with none: "
                + MethodHandles.classData(lookup, "_", Shape.class));
        System.out.println("Nest host: " + hidden.getNestHost() + ", nest mate: "
                + hidden.isNestmateOf(Holder.class));

        // the class names itself in its code
        Object other = hidden.getMethod("another").invoke(null);
        System.out.println("It makes an object of itself: " + (other.getClass() == hidden));
        System.out.println("It counts in its own field: " + hidden.getField("made").getInt(null));

        Lookup withList = lookup.defineHiddenClassWithClassData(
                generate("Generated", true), List.of("first", 2), false);
        System.out.println("Second of the class data: " + MethodHandles.classDataAt(withList, "_", Integer.class, 1));
        System.out.println("Counts of another class of the same bytes: "
                + withList.lookupClass().getField("made").getInt(null));
    }

    private static void names(Lookup lookup) throws Exception {
        Class<?> hidden = lookup.defineHiddenClass(generate("Named", false), false).lookupClass();
        Class<?> array = hidden.arrayType();
        System.out.println("Hidden: " + hidden.isHidden() + ", an array: " + array.isHidden()
                + ", this class: " + HiddenClassExample.class.isHidden() + ", int: " + int.class.isHidden());
        name("getName", hidden.getName());
        name("getSimpleName", hidden.getSimpleName());
        name("getCanonicalName", hidden.getCanonicalName());
        name("getTypeName", hidden.getTypeName());
        name("getPackageName", hidden.getPackageName());
        name("descriptorString", hidden.descriptorString());
        name("toString", hidden.toString());
        name("toGenericString", hidden.toGenericString());
        name("describeConstable", hidden.describeConstable().toString());
        name("array getName", array.getName());
        name("array of arrays getName", array.arrayType().getName());
        name("array getSimpleName", array.getSimpleName());
        name("array getCanonicalName", array.getCanonicalName());
        name("array descriptorString", array.descriptorString());
        name("array of an instance", Array.newInstance(hidden, 2).getClass().getName());
        System.out.println("One class of arrays: " + (Array.newInstance(hidden, 0).getClass() == array));
        System.out.println("Its elements: " + (array.getComponentType() == hidden));

        for (String name : List.of(hidden.getName(), PACKAGE + ".Named")) {
            try {
                System.out.println("Found " + Class.forName(name));
            } catch (ClassNotFoundException e) {
                name("Not found", e.getMessage());
            }
        }
        Class<?> again = lookup.defineHiddenClass(generate("Named", false), false).lookupClass();
        System.out.println("The same bytes again are another class: "
                + (again != hidden && !again.getName().equals(hidden.getName())));
    }

    private static void initialized(Lookup lookup) throws Exception {
        System.out.println("Before the definition");
        Class<?> hidden = lookup.defineHiddenClass(generate("Initialized", false), true).lookupClass();
        System.out.println("After it");
        System.out.println("Host of itself: " + (hidden.getNestHost() == hidden)
                + ", members: " + hidden.getNestMembers().length);
    }

    private static void notHidden(Lookup lookup) throws Exception {
        byte[] bytes = generate("Plain", false);
        Class<?> plain = lookup.defineClass(bytes);
        System.out.println("Defined " + plain + ", hidden: " + plain.isHidden());
        System.out.println("The same loader: " + (plain.getClassLoader() == HiddenClassExample.class.getClassLoader()));
        System.out.println("Found by its name: " + (Class.forName(PACKAGE + ".Plain") == plain));
        System.out.println("Name of an array: " + plain.arrayType().getName());
        try {
            lookup.defineClass(bytes);
        } catch (LinkageError e) {
            System.out.println(e);
        }
    }

    private static void ofTheJdk() {
        int captured = Integer.parseInt("4");
        Shape lambda = () -> captured + 1;
        Shape reference = List.of(1, 2)::size;
        for (Shape shape : List.of(lambda, reference)) {
            Class<?> type = shape.getClass();
            System.out.println("A lambda is hidden: " + type.isHidden() + ", synthetic: " + type.isSynthetic()
                    + ", its host: " + type.getNestHost() + ", area: " + shape.area());
            name("Its name", type.getName().replaceAll("Lambda.*/", "Lambda/"));
        }
    }

    /** Prints a name with no number of a hidden class, which each run has another of. */
    private static void name(String what, String name) {
        System.out.println(what + ": " + (name == null ? null : name.replaceAll("0x[0-9a-f]+", "0x***")));
    }

    /** The class file of a class that prints when it is initialized. */
    private static byte[] generate(String name, boolean withData) {
        ClassDesc self = ClassDesc.of(PACKAGE, name);
        ClassDesc printer = ClassDesc.ofDescriptor(PrintStream.class.descriptorString());
        return ClassFile.of().build(self, type -> {
            type.withFlags(ClassFile.ACC_PUBLIC | ClassFile.ACC_FINAL | ClassFile.ACC_SUPER);
            type.withInterfaceSymbols(SHAPE);
            type.withField("made", ConstantDescs.CD_int, ClassFile.ACC_PUBLIC | ClassFile.ACC_STATIC);
            type.withMethodBody("<clinit>", ConstantDescs.MTD_void, ClassFile.ACC_STATIC, code -> code
                    .getstatic(ClassDesc.of("java.lang.System"), "out", printer)
                    .ldc(name + " is initialized")
                    .invokevirtual(printer, "println", MethodTypeDesc.of(ConstantDescs.CD_void, ConstantDescs.CD_String))
                    .return_());
            type.withMethodBody("<init>", ConstantDescs.MTD_void, ClassFile.ACC_PUBLIC, code -> code
                    .aload(0)
                    .invokespecial(ConstantDescs.CD_Object, "<init>", ConstantDescs.MTD_void)
                    .getstatic(self, "made", ConstantDescs.CD_int)
                    .iconst_1()
                    .iadd()
                    .putstatic(self, "made", ConstantDescs.CD_int)
                    .return_());
            type.withMethodBody("another", MethodTypeDesc.of(ConstantDescs.CD_Object),
                    ClassFile.ACC_PUBLIC | ClassFile.ACC_STATIC, code -> code
                    .new_(self)
                    .dup()
                    .invokespecial(self, "<init>", ConstantDescs.MTD_void)
                    .areturn());
            type.withMethodBody("area", MethodTypeDesc.of(ConstantDescs.CD_int), ClassFile.ACC_PUBLIC, code -> {
                if (withData) {
                    code.ldc(DynamicConstantDesc.ofNamed(ConstantDescs.BSM_CLASS_DATA, "_", SHAPE))
                            .invokeinterface(SHAPE, "area", MethodTypeDesc.of(ConstantDescs.CD_int))
                            .invokestatic(ClassDesc.ofDescriptor(Holder.class.descriptorString()), "secret",
                                    MethodTypeDesc.of(ConstantDescs.CD_int))
                            .iadd();
                } else {
                    code.iconst_0();
                }
                code.ireturn();
            });
        });
    }
}

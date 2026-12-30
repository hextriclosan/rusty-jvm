package samples.inheritance.mostspecificinterface;

/**
 * A class gets a method from its interfaces: the default method of the most specific of them,
 * wherever the class names that interface. `Checked` declares `check` with no code, and
 * `SelfChecked`, which is below it, gives the code. A class that names an interface with only
 * the declaration first, as `Provider`, runs the default all the same.
 */
public class DefaultMethodOfMostSpecificInterfaceExample {
    public static void main(String[] args) {
        // the interface with only the declaration is named first, and second
        show("declaration first", new DeclarationFirst());
        show("default first", new DefaultFirst());
        // the class above names the interfaces
        show("class below", new ClassBelow());
        // the class above has the declaration, and the class below adds the default
        show("default added below", new DefaultAddedBelow());
        // a default below another default goes before it
        show("deeper default named last", new DeeperNamedLast());
        show("deeper default named first", new DeeperNamedFirst());
        show("deeper default of the class above", new DeeperOfTheClassAbove());
        // the method of a class goes before every default
        show("own method", new OwnMethod());
        show("method of the class above", new MethodOfTheClassAbove());

        // a call by each type that has the method runs the same one
        DeclarationFirst object = new DeclarationFirst();
        Checked asChecked = object;
        Provider asProvider = object;
        SelfChecked asSelfChecked = object;
        System.out.println("by the class: " + object.check("a"));
        System.out.println("by Checked: " + asChecked.check("b"));
        System.out.println("by Provider: " + asProvider.check("c"));
        System.out.println("by SelfChecked: " + asSelfChecked.check("d"));

        // a default that returns a value of two slots, and one that returns nothing
        System.out.println("weight: " + asProvider.weight(3));
        StringBuilder log = new StringBuilder();
        asProvider.note(log);
        asChecked.note(log);
        System.out.println("noted: " + log);

        // many calls, as a loop that gets machine code makes them
        Checked[] all = {
            new DeclarationFirst(), new DefaultFirst(), new DeeperNamedLast(), new OwnMethod()
        };
        long sum = 0;
        for (int i = 0; i < 20_000; i++) {
            sum += all[i & 3].check("x").length() + all[i & 3].weight(i);
        }
        System.out.println("sum: " + sum);
    }

    static void show(String what, Checked checked) {
        System.out.println(what + ": " + checked.check(checked.name()));
    }
}

interface Checked {
    String check(String what);

    long weight(int base);

    void note(StringBuilder log);

    String name();
}

interface Provider extends Checked {
    default String name() {
        return "provider";
    }
}

interface SelfChecked extends Checked {
    default String check(String what) {
        return "SelfChecked checks " + what;
    }

    default long weight(int base) {
        return base * 10_000_000_000L;
    }

    default void note(StringBuilder log) {
        log.append("[noted by SelfChecked]");
    }
}

interface DeeplyChecked extends SelfChecked {
    default String check(String what) {
        return "DeeplyChecked checks " + what;
    }
}

class DeclarationFirst implements Provider, SelfChecked {
}

class DefaultFirst implements SelfChecked, Provider {
}

class ClassBelow extends DeclarationFirst {
}

abstract class OnlyDeclared implements Provider {
}

class DefaultAddedBelow extends OnlyDeclared implements SelfChecked {
}

class DeeperNamedLast implements Provider, SelfChecked, DeeplyChecked {
}

class DeeperNamedFirst implements DeeplyChecked, SelfChecked, Provider {
}

class DeeperOfTheClassAbove extends DeclarationFirst implements DeeplyChecked {
}

class OwnMethod implements Provider, SelfChecked {
    public String check(String what) {
        return "OwnMethod checks " + what;
    }
}

class WithMethod {
    public String check(String what) {
        return "WithMethod checks " + what;
    }
}

class MethodOfTheClassAbove extends WithMethod implements Provider, SelfChecked {
}

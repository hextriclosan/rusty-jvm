package samples.reflection.nestmembers;

import java.io.IOException;
import java.io.InputStream;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodHandles.Lookup;
import java.util.Arrays;

/**
 * The nest of a class: its host and its members, as the class files name them, and the nest of
 * a hidden class, which is that of the class that defined it when it is asked for so.
 */
public class NestMembersExample {
    public static void main(String[] args) throws Exception {
        class Local {
        }
        Object anonymous = new Object() {
        };

        members("the host", NestMembersExample.class);
        members("a member", Member.class);
        members("a member of a member", Member.Deep.class);
        members("a local class", Local.class);
        members("an anonymous class", anonymous.getClass());
        members("a class alone", Alone.class);
        members("a class with a dollar", Dollar$Name.class);
        members("an array", Member[].class);
        members("a primitive", int.class);
        members("a class of the JDK", java.util.Optional.class);

        mates("two members", Member.class, Member.Deep.class);
        mates("a member and a class alone", Member.class, Alone.class);
        mates("two classes with a dollar", Dollar$Name.class, Dollar$Other.class);
        mates("two arrays", Member[].class, Member[].class);
        mates("two primitives", int.class, int.class);

        Runnable lambda = () -> {
        };
        System.out.println("The host of a lambda: " + lambda.getClass().getNestHost());
        mates("a lambda and a member", lambda.getClass(), Member.class);

        hidden();
    }

    private static void hidden() throws Exception {
        Lookup lookup = MethodHandles.lookup();
        byte[] alone = bytesOf(Alone.class);
        byte[] member = bytesOf(Member.Deep.class);

        Class<?> mate = lookup.defineHiddenClass(alone, false, Lookup.ClassOption.NESTMATE).lookupClass();
        hidden("a hidden mate", mate);
        Class<?> ofMember = MethodHandles.privateLookupIn(Member.class, lookup)
                .defineHiddenClass(alone, false, Lookup.ClassOption.NESTMATE).lookupClass();
        hidden("a hidden mate of a member", ofMember);
        mates("two hidden mates", mate, ofMember);

        hidden("a hidden class alone", lookup.defineHiddenClass(alone, false).lookupClass());
        hidden("a hidden class made of a member", lookup.defineHiddenClass(member, false).lookupClass());
    }

    private static void hidden(String what, Class<?> hidden) {
        Class<?> host = hidden.getNestHost();
        Class<?>[] members = hidden.getNestMembers();
        System.out.println(what + ": its host is " + (host == hidden ? "itself" : host)
                + ", members: " + members.length + ", the first is the host: " + (members[0] == host)
                + ", mate of the main class: " + hidden.isNestmateOf(NestMembersExample.class));
    }

    private static void members(String what, Class<?> type) {
        System.out.println(what + ": " + type.getNestHost() + " " + Arrays.toString(type.getNestMembers()));
    }

    private static void mates(String what, Class<?> one, Class<?> other) {
        System.out.println(what + " are nest mates: " + one.isNestmateOf(other));
    }

    private static byte[] bytesOf(Class<?> type) throws IOException {
        String name = type.getName();
        try (InputStream in = type.getResourceAsStream(name.substring(name.lastIndexOf('.') + 1) + ".class")) {
            return in.readAllBytes();
        }
    }

    static class Member {
        static class Deep {
        }
    }
}

class Alone {
}

class Dollar$Name {
}

class Dollar$Other {
}

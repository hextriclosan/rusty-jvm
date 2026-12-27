package samples.system.nanotime;

/** The first time a program asks for, before anything else of it has run. */
public class NanoTimeFirstCallExample {
    public static void main(String[] args) {
        long first = System.nanoTime();
        long second = System.nanoTime();
        System.out.println("the first time told is after the start of the VM: " + (first > 0)
                + ", and the next is not before it: " + (second >= first));
    }
}

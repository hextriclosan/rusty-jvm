package samples.tracing;

/**
 * One conversion on a line of its own, for the test of what a trace tells of an instruction:
 * the instruction, in the span of its class and its line.
 */
public class InstructionTraceExample {
    public static void main(String[] args) {
        int number = args.length + 7;
        long converted = number;
        System.out.println(converted);
    }
}

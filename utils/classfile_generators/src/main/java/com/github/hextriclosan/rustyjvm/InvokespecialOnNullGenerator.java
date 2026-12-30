package com.github.hextriclosan.rustyjvm;

import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Label;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;

import static com.github.hextriclosan.rustyjvm.Constants.OUTPUT_PATH;

/**
 * An {@code invokespecial} of a private method on a null reference. A javac before Java 11
 * makes that instruction for a call of a private method, and the javac of today makes
 * {@code invokevirtual}, so only an older class file has it. JVMS §6.5 requires a
 * {@code NullPointerException}, thrown at the instruction: the method does not run.
 */
public class InvokespecialOnNullGenerator {
    private static final String PACKAGE = "samples/opcodes/invokespecial";
    private static final String CLASS_NAME = "InvokespecialOnNullGeneratedExample";
    private static final String FULL_NAME = PACKAGE + "/" + CLASS_NAME;
    private static final String OF_THIS = "L" + FULL_NAME + ";";
    private static final String NPE = "java/lang/NullPointerException";

    public static void main(String[] args) throws IOException {
        ClassWriter cw = new ClassWriter(ClassWriter.COMPUTE_FRAMES | ClassWriter.COMPUTE_MAXS);
        // a class file of Java 8, as the javac of that release makes it
        cw.visit(Opcodes.V1_8, Opcodes.ACC_PUBLIC, FULL_NAME, null, "java/lang/Object", null);
        cw.visitField(Opcodes.ACC_PRIVATE, "field", "I", null, null).visitEnd();

        // `public <init>()`: `field = 7`
        MethodVisitor mv = cw.visitMethod(Opcodes.ACC_PUBLIC, "<init>", "()V", null, null);
        mv.visitCode();
        mv.visitVarInsn(Opcodes.ALOAD, 0);
        mv.visitMethodInsn(Opcodes.INVOKESPECIAL, "java/lang/Object", "<init>", "()V", false);
        mv.visitVarInsn(Opcodes.ALOAD, 0);
        mv.visitIntInsn(Opcodes.BIPUSH, 7);
        mv.visitFieldInsn(Opcodes.PUTFIELD, FULL_NAME, "field", "I");
        mv.visitInsn(Opcodes.RETURN);
        mv.visitMaxs(0, 0);
        mv.visitEnd();

        // `private int five()`: does not look at the object
        mv = cw.visitMethod(Opcodes.ACC_PRIVATE, "five", "()I", null, null);
        mv.visitCode();
        mv.visitInsn(Opcodes.ICONST_5);
        mv.visitInsn(Opcodes.IRETURN);
        mv.visitMaxs(0, 0);
        mv.visitEnd();

        // `private int seven()`: reads a field of the object
        mv = cw.visitMethod(Opcodes.ACC_PRIVATE, "seven", "()I", null, null);
        mv.visitCode();
        mv.visitVarInsn(Opcodes.ALOAD, 0);
        mv.visitFieldInsn(Opcodes.GETFIELD, FULL_NAME, "field", "I");
        mv.visitInsn(Opcodes.IRETURN);
        mv.visitMaxs(0, 0);
        mv.visitEnd();

        calls(cw);
        once(cw, "five");
        once(cw, "seven");

        // `public static void main(String[])`:
        // println(calls(new Example(), 50)); println(calls(null, 50)); five(null); seven(null);
        mv = cw.visitMethod(Opcodes.ACC_PUBLIC | Opcodes.ACC_STATIC, "main", "([Ljava/lang/String;)V", null, null);
        mv.visitCode();
        mv.visitFieldInsn(Opcodes.GETSTATIC, "java/lang/System", "out", "Ljava/io/PrintStream;");
        mv.visitTypeInsn(Opcodes.NEW, FULL_NAME);
        mv.visitInsn(Opcodes.DUP);
        mv.visitMethodInsn(Opcodes.INVOKESPECIAL, FULL_NAME, "<init>", "()V", false);
        mv.visitIntInsn(Opcodes.BIPUSH, 50);
        mv.visitMethodInsn(Opcodes.INVOKESTATIC, FULL_NAME, "calls", "(" + OF_THIS + "I)I", false);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/io/PrintStream", "println", "(I)V", false);
        mv.visitFieldInsn(Opcodes.GETSTATIC, "java/lang/System", "out", "Ljava/io/PrintStream;");
        mv.visitInsn(Opcodes.ACONST_NULL);
        mv.visitIntInsn(Opcodes.BIPUSH, 50);
        mv.visitMethodInsn(Opcodes.INVOKESTATIC, FULL_NAME, "calls", "(" + OF_THIS + "I)I", false);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/io/PrintStream", "println", "(I)V", false);
        mv.visitInsn(Opcodes.ACONST_NULL);
        mv.visitMethodInsn(Opcodes.INVOKESTATIC, FULL_NAME, "fiveOnce", "(" + OF_THIS + ")V", false);
        mv.visitInsn(Opcodes.ACONST_NULL);
        mv.visitMethodInsn(Opcodes.INVOKESTATIC, FULL_NAME, "sevenOnce", "(" + OF_THIS + ")V", false);
        mv.visitInsn(Opcodes.RETURN);
        mv.visitMaxs(0, 0);
        mv.visitEnd();

        cw.visitEnd();

        File outputDir = new File(OUTPUT_PATH + '/' + PACKAGE);
        outputDir.mkdirs();
        try (FileOutputStream fos = new FileOutputStream(new File(outputDir, CLASS_NAME + ".class"))) {
            fos.write(cw.toByteArray());
        }
        System.out.println("class written successfully.");
    }

    /**
     * {@code private static int calls(Example object, int rounds)}: a loop that calls the two
     * private methods on {@code object} by {@code invokespecial}, and adds a thousand for each
     * round in which that throws a {@code NullPointerException}. A call on null that ran the
     * first method would add its five as well.
     *
     * <pre>
     * int sum = 0;
     * for (int i = 0; i < rounds; i++) {
     *     try { sum += object.five(); sum += object.seven(); }
     *     catch (NullPointerException e) { sum += 1000; }
     * }
     * return sum;
     * </pre>
     */
    private static void calls(ClassWriter cw) {
        MethodVisitor mv = cw.visitMethod(Opcodes.ACC_PRIVATE | Opcodes.ACC_STATIC, "calls", "(" + OF_THIS + "I)I", null, null);
        mv.visitCode();
        Label start = new Label();
        Label end = new Label();
        Label handler = new Label();
        Label next = new Label();
        Label head = new Label();
        Label out = new Label();
        mv.visitTryCatchBlock(start, end, handler, NPE);

        mv.visitInsn(Opcodes.ICONST_0);
        mv.visitVarInsn(Opcodes.ISTORE, 2); // sum
        mv.visitInsn(Opcodes.ICONST_0);
        mv.visitVarInsn(Opcodes.ISTORE, 3); // i
        mv.visitLabel(head);
        mv.visitVarInsn(Opcodes.ILOAD, 3);
        mv.visitVarInsn(Opcodes.ILOAD, 1);
        mv.visitJumpInsn(Opcodes.IF_ICMPGE, out);

        mv.visitLabel(start);
        for (String method : new String[] {"five", "seven"}) {
            mv.visitVarInsn(Opcodes.ILOAD, 2);
            mv.visitVarInsn(Opcodes.ALOAD, 0);
            mv.visitMethodInsn(Opcodes.INVOKESPECIAL, FULL_NAME, method, "()I", false);
            mv.visitInsn(Opcodes.IADD);
            mv.visitVarInsn(Opcodes.ISTORE, 2);
        }
        mv.visitLabel(end);
        mv.visitJumpInsn(Opcodes.GOTO, next);

        mv.visitLabel(handler); // the exception is on the stack
        mv.visitInsn(Opcodes.POP);
        mv.visitIincInsn(2, 1000);

        mv.visitLabel(next);
        mv.visitIincInsn(3, 1);
        mv.visitJumpInsn(Opcodes.GOTO, head);

        mv.visitLabel(out);
        mv.visitVarInsn(Opcodes.ILOAD, 2);
        mv.visitInsn(Opcodes.IRETURN);
        mv.visitMaxs(0, 0);
        mv.visitEnd();
    }

    /**
     * {@code private static void <method>Once(Example object)}: one call of the private method
     * {@code method} on {@code object} by {@code invokespecial}. It writes what the method
     * returns, or the message of the {@code NullPointerException}, the method that is first in
     * its stack trace, and how many frames the stack trace has.
     *
     * <pre>
     * try { System.out.println(object.method()); }
     * catch (NullPointerException e) {
     *     System.out.println(e.getMessage());
     *     System.out.println(e.getStackTrace()[0].getMethodName());
     *     System.out.println(e.getStackTrace().length);
     * }
     * </pre>
     */
    private static void once(ClassWriter cw, String method) {
        MethodVisitor mv = cw.visitMethod(Opcodes.ACC_PRIVATE | Opcodes.ACC_STATIC, method + "Once", "(" + OF_THIS + ")V", null, null);
        mv.visitCode();
        Label start = new Label();
        Label end = new Label();
        Label handler = new Label();
        Label done = new Label();
        mv.visitTryCatchBlock(start, end, handler, NPE);

        mv.visitLabel(start);
        mv.visitFieldInsn(Opcodes.GETSTATIC, "java/lang/System", "out", "Ljava/io/PrintStream;");
        mv.visitVarInsn(Opcodes.ALOAD, 0);
        mv.visitMethodInsn(Opcodes.INVOKESPECIAL, FULL_NAME, method, "()I", false);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/io/PrintStream", "println", "(I)V", false);
        mv.visitLabel(end);
        mv.visitJumpInsn(Opcodes.GOTO, done);

        mv.visitLabel(handler); // the exception is on the stack
        mv.visitVarInsn(Opcodes.ASTORE, 1);
        mv.visitFieldInsn(Opcodes.GETSTATIC, "java/lang/System", "out", "Ljava/io/PrintStream;");
        mv.visitVarInsn(Opcodes.ALOAD, 1);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, NPE, "getMessage", "()Ljava/lang/String;", false);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/io/PrintStream", "println", "(Ljava/lang/String;)V", false);
        mv.visitFieldInsn(Opcodes.GETSTATIC, "java/lang/System", "out", "Ljava/io/PrintStream;");
        mv.visitVarInsn(Opcodes.ALOAD, 1);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, NPE, "getStackTrace", "()[Ljava/lang/StackTraceElement;", false);
        mv.visitInsn(Opcodes.ICONST_0);
        mv.visitInsn(Opcodes.AALOAD);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/lang/StackTraceElement", "getMethodName", "()Ljava/lang/String;", false);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/io/PrintStream", "println", "(Ljava/lang/String;)V", false);
        mv.visitFieldInsn(Opcodes.GETSTATIC, "java/lang/System", "out", "Ljava/io/PrintStream;");
        mv.visitVarInsn(Opcodes.ALOAD, 1);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, NPE, "getStackTrace", "()[Ljava/lang/StackTraceElement;", false);
        mv.visitInsn(Opcodes.ARRAYLENGTH);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/io/PrintStream", "println", "(I)V", false);

        mv.visitLabel(done);
        mv.visitInsn(Opcodes.RETURN);
        mv.visitMaxs(0, 0);
        mv.visitEnd();
    }
}

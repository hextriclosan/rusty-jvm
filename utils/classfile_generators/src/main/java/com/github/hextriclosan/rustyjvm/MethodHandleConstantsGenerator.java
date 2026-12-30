package com.github.hextriclosan.rustyjvm;

import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Handle;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;

import static com.github.hextriclosan.rustyjvm.Constants.OUTPUT_PATH;

/**
 * Method handle constants of the kinds that the javac of today never makes for a class
 * file: {@code getStatic}, {@code putStatic}, {@code getField}, {@code putField} and
 * {@code invokeSpecial}, each loaded by {@code ldc} and called, and one of the kind
 * {@code invokeSpecial} as the method of a lambda, which is how a javac before Java 9 made
 * a reference to a private method of an object ({@code this::add}).
 */
public class MethodHandleConstantsGenerator {
    private static final String PACKAGE = "samples/methodhandles/constants";
    private static final String CLASS_NAME = "MethodHandleConstantsGeneratedExample";
    private static final String FULL_NAME = PACKAGE + "/" + CLASS_NAME;
    private static final String OF_THIS = "L" + FULL_NAME + ";";
    private static final String HANDLE = "java/lang/invoke/MethodHandle";
    private static final String OPERATOR = "java/util/function/IntUnaryOperator";

    public static void main(String[] args) throws IOException {
        ClassWriter cw = new ClassWriter(ClassWriter.COMPUTE_FRAMES | ClassWriter.COMPUTE_MAXS);
        // a class file of Java 8, as the javac of that release makes it
        cw.visit(Opcodes.V1_8, Opcodes.ACC_PUBLIC, FULL_NAME, null, "java/lang/Object", null);
        cw.visitField(Opcodes.ACC_PRIVATE | Opcodes.ACC_STATIC, "counter", "I", null, null).visitEnd();
        cw.visitField(Opcodes.ACC_PRIVATE, "amount", "I", null, null).visitEnd();

        // `public <init>()`
        MethodVisitor mv = cw.visitMethod(Opcodes.ACC_PUBLIC, "<init>", "()V", null, null);
        mv.visitCode();
        mv.visitVarInsn(Opcodes.ALOAD, 0);
        mv.visitMethodInsn(Opcodes.INVOKESPECIAL, "java/lang/Object", "<init>", "()V", false);
        mv.visitInsn(Opcodes.RETURN);
        mv.visitMaxs(0, 0);
        mv.visitEnd();

        // `private int add(int more)`: `return amount + more`
        mv = cw.visitMethod(Opcodes.ACC_PRIVATE, "add", "(I)I", null, null);
        mv.visitCode();
        mv.visitVarInsn(Opcodes.ALOAD, 0);
        mv.visitFieldInsn(Opcodes.GETFIELD, FULL_NAME, "amount", "I");
        mv.visitVarInsn(Opcodes.ILOAD, 1);
        mv.visitInsn(Opcodes.IADD);
        mv.visitInsn(Opcodes.IRETURN);
        mv.visitMaxs(0, 0);
        mv.visitEnd();

        mv = cw.visitMethod(Opcodes.ACC_PUBLIC | Opcodes.ACC_STATIC, "main", "([Ljava/lang/String;)V",
                null, new String[]{"java/lang/Throwable"});
        mv.visitCode();

        // putStatic and then getStatic: `counter = 9; print(counter)`
        mv.visitLdcInsn(new Handle(Opcodes.H_PUTSTATIC, FULL_NAME, "counter", "I", false));
        mv.visitIntInsn(Opcodes.BIPUSH, 9);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, HANDLE, "invokeExact", "(I)V", false);
        mv.visitLdcInsn(new Handle(Opcodes.H_GETSTATIC, FULL_NAME, "counter", "I", false));
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, HANDLE, "invokeExact", "()I", false);
        print(mv);

        // local 1: a new object of this class
        mv.visitTypeInsn(Opcodes.NEW, FULL_NAME);
        mv.visitInsn(Opcodes.DUP);
        mv.visitMethodInsn(Opcodes.INVOKESPECIAL, FULL_NAME, "<init>", "()V", false);
        mv.visitVarInsn(Opcodes.ASTORE, 1);

        // putField and then getField: `object.amount = 11; print(object.amount)`
        mv.visitLdcInsn(new Handle(Opcodes.H_PUTFIELD, FULL_NAME, "amount", "I", false));
        mv.visitVarInsn(Opcodes.ALOAD, 1);
        mv.visitIntInsn(Opcodes.BIPUSH, 11);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, HANDLE, "invokeExact", "(" + OF_THIS + "I)V", false);
        mv.visitLdcInsn(new Handle(Opcodes.H_GETFIELD, FULL_NAME, "amount", "I", false));
        mv.visitVarInsn(Opcodes.ALOAD, 1);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, HANDLE, "invokeExact", "(" + OF_THIS + ")I", false);
        print(mv);

        // invokeSpecial of a private method: `print(object.add(31))`
        Handle add = new Handle(Opcodes.H_INVOKESPECIAL, FULL_NAME, "add", "(I)I", false);
        mv.visitLdcInsn(add);
        mv.visitVarInsn(Opcodes.ALOAD, 1);
        mv.visitIntInsn(Opcodes.BIPUSH, 31);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, HANDLE, "invokeExact", "(" + OF_THIS + "I)I", false);
        print(mv);

        // the same handle as the method of a lambda: `IntUnaryOperator operator = object::add;
        // print(operator.applyAsInt(100))`
        Handle metafactory = new Handle(Opcodes.H_INVOKESTATIC, "java/lang/invoke/LambdaMetafactory",
                "metafactory",
                "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;"
                        + "Ljava/lang/invoke/MethodType;Ljava/lang/invoke/MethodHandle;"
                        + "Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;",
                false);
        mv.visitVarInsn(Opcodes.ALOAD, 1);
        mv.visitInvokeDynamicInsn("applyAsInt", "(" + OF_THIS + ")L" + OPERATOR + ";", metafactory,
                Type.getType("(I)I"), add, Type.getType("(I)I"));
        mv.visitIntInsn(Opcodes.BIPUSH, 100);
        mv.visitMethodInsn(Opcodes.INVOKEINTERFACE, OPERATOR, "applyAsInt", "(I)I", true);
        print(mv);

        // each constant is one handle, however often it is loaded
        mv.visitLdcInsn(add);
        mv.visitLdcInsn(add);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/lang/Object", "equals", "(Ljava/lang/Object;)Z", false);
        mv.visitFieldInsn(Opcodes.GETSTATIC, "java/lang/System", "out", "Ljava/io/PrintStream;");
        mv.visitInsn(Opcodes.SWAP);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/io/PrintStream", "println", "(Z)V", false);

        // what a handle is of
        mv.visitFieldInsn(Opcodes.GETSTATIC, "java/lang/System", "out", "Ljava/io/PrintStream;");
        mv.visitLdcInsn(new Handle(Opcodes.H_GETFIELD, FULL_NAME, "amount", "I", false));
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, HANDLE, "type", "()Ljava/lang/invoke/MethodType;", false);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/io/PrintStream", "println", "(Ljava/lang/Object;)V", false);
        mv.visitFieldInsn(Opcodes.GETSTATIC, "java/lang/System", "out", "Ljava/io/PrintStream;");
        mv.visitLdcInsn(add);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, HANDLE, "type", "()Ljava/lang/invoke/MethodType;", false);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/io/PrintStream", "println", "(Ljava/lang/Object;)V", false);

        mv.visitInsn(Opcodes.RETURN);
        mv.visitMaxs(0, 0);
        mv.visitEnd();
        cw.visitEnd();

        File outputDir = new File(OUTPUT_PATH + '/' + PACKAGE);
        outputDir.mkdirs();
        try (FileOutputStream fos = new FileOutputStream(new File(outputDir, CLASS_NAME + ".class"))) {
            fos.write(cw.toByteArray());
        }
    }

    // prints the int on top of the operand stack
    private static void print(MethodVisitor mv) {
        mv.visitFieldInsn(Opcodes.GETSTATIC, "java/lang/System", "out", "Ljava/io/PrintStream;");
        mv.visitInsn(Opcodes.SWAP);
        mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/io/PrintStream", "println", "(I)V", false);
    }
}

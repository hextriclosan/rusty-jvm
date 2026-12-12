// Calls into Java with the variadic JNI functions: the ones taking `...` and, through the
// wrappers below, the ones taking a `va_list`. It is C because Rust can't make a `va_list`.

#include <jni.h>
#include <stdarg.h>
#include <stdio.h>

// What every method of `JniVariadicDemo.java` takes: one argument of each type, and then more
// ints and doubles than a calling convention has registers for, so that some go on the stack.
#define SIGNATURE "(ZBCSIJFDLjava/lang/Object;IIIIIDDDDDDDD)"
#define ARGUMENTS \
    JNI_TRUE, -101, 0xabcd, -23456, 123456, (jlong)0x1122334455667788LL, 1.25, -2.5, receiver, \
    1, 2, 3, 4, 5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0

// The `va_list` functions of a return type, taking their arguments as `...`.
#define DEFINE_LIST_CALLS(Name, Type) \
    static Type call_##Name##_list(JNIEnv *env, jobject receiver, jmethodID method, ...) { \
        va_list arguments; \
        va_start(arguments, method); \
        Type result = (*env)->Call##Name##MethodV(env, receiver, method, arguments); \
        va_end(arguments); \
        return result; \
    } \
    static Type nonvirtual_##Name##_list(JNIEnv *env, jobject receiver, jclass target, \
                                         jmethodID method, ...) { \
        va_list arguments; \
        va_start(arguments, method); \
        Type result = \
            (*env)->CallNonvirtual##Name##MethodV(env, receiver, target, method, arguments); \
        va_end(arguments); \
        return result; \
    } \
    static Type static_##Name##_list(JNIEnv *env, jclass target, jmethodID method, ...) { \
        va_list arguments; \
        va_start(arguments, method); \
        Type result = (*env)->CallStatic##Name##MethodV(env, target, method, arguments); \
        va_end(arguments); \
        return result; \
    }

DEFINE_LIST_CALLS(Object, jobject)
DEFINE_LIST_CALLS(Boolean, jboolean)
DEFINE_LIST_CALLS(Byte, jbyte)
DEFINE_LIST_CALLS(Char, jchar)
DEFINE_LIST_CALLS(Short, jshort)
DEFINE_LIST_CALLS(Int, jint)
DEFINE_LIST_CALLS(Long, jlong)
DEFINE_LIST_CALLS(Float, jfloat)
DEFINE_LIST_CALLS(Double, jdouble)

static void call_Void_list(JNIEnv *env, jobject receiver, jmethodID method, ...) {
    va_list arguments;
    va_start(arguments, method);
    (*env)->CallVoidMethodV(env, receiver, method, arguments);
    va_end(arguments);
}

static void nonvirtual_Void_list(JNIEnv *env, jobject receiver, jclass target, jmethodID method,
                                 ...) {
    va_list arguments;
    va_start(arguments, method);
    (*env)->CallNonvirtualVoidMethodV(env, receiver, target, method, arguments);
    va_end(arguments);
}

static void static_Void_list(JNIEnv *env, jclass target, jmethodID method, ...) {
    va_list arguments;
    va_start(arguments, method);
    (*env)->CallStaticVoidMethodV(env, target, method, arguments);
    va_end(arguments);
}

static jobject new_object_list(JNIEnv *env, jclass target, jmethodID method, ...) {
    va_list arguments;
    va_start(arguments, method);
    jobject result = (*env)->NewObjectV(env, target, method, arguments);
    va_end(arguments);
    return result;
}

// Calls twice with one `va_list`: a function that takes one reads a copy of it.
static jboolean call_twice_with_one_list(JNIEnv *env, jobject receiver, jmethodID method, ...) {
    va_list arguments;
    va_start(arguments, method);
    jint first = (*env)->CallIntMethodV(env, receiver, method, arguments);
    jint second = 0;
    if (!(*env)->ExceptionCheck(env)) {
        second = (*env)->CallIntMethodV(env, receiver, method, arguments);
    }
    va_end(arguments);
    return first == 654321 && second == 654321;
}

// Fails the native method, naming the check on stderr, along with the pending exception, if any.
#define CHECK(condition, name) \
    do { \
        if (!(condition)) { \
            fprintf(stderr, "variadic check failed: %s\n", name); \
            fflush(stderr); \
            if ((*env)->ExceptionCheck(env)) { \
                (*env)->ExceptionDescribe(env); \
            } \
            return JNI_FALSE; \
        } \
    } while (0)

// Makes a call, which is to throw nothing, and checks its `result` with `matches`.
#define CHECK_CALL(Type, call, matches, name) \
    do { \
        Type result = call; \
        CHECK(!(*env)->ExceptionCheck(env), name ": exception"); \
        CHECK(matches, name); \
    } while (0)

#define CHECK_VOID_CALL(call, name) \
    do { \
        call; \
        CHECK(!(*env)->ExceptionCheck(env), name ": exception"); \
    } while (0)

// Makes a call, which is to throw and to return zero.
#define CHECK_THROWS(Type, call, name) \
    do { \
        Type result = call; \
        CHECK((*env)->ExceptionCheck(env), name ": no exception"); \
        (*env)->ExceptionClear(env); \
        CHECK(result == 0, name ": result"); \
    } while (0)

// Makes a call, which is to throw NullPointerException and to return zero.
#define CHECK_THROWS_NULL_POINTER(Type, call, name) \
    do { \
        Type result = call; \
        jthrowable thrown = (*env)->ExceptionOccurred(env); \
        CHECK(thrown, name ": no exception"); \
        (*env)->ExceptionClear(env); \
        jclass npe = (*env)->FindClass(env, "java/lang/NullPointerException"); \
        CHECK(npe && (*env)->IsInstanceOf(env, thrown, npe), name ": not NullPointerException"); \
        CHECK(result == 0, name ": result"); \
    } while (0)

// Calls `value<Name>` and `static<Name>` with each of the six functions of their return type.
// A virtual call runs the method of Child, the class of the receiver, which may override it.
#define CHECK_CALLS(Name, Type, Return, virtual_matches, matches) \
    do { \
        jmethodID method = (*env)->GetMethodID(env, base, "value" #Name, SIGNATURE Return); \
        jmethodID static_method = \
            (*env)->GetStaticMethodID(env, base, "static" #Name, SIGNATURE Return); \
        CHECK(method && static_method, "method IDs of value" #Name " and static" #Name); \
        CHECK_CALL(Type, (*env)->Call##Name##Method(env, receiver, method, ARGUMENTS), \
                   virtual_matches, "Call" #Name "Method"); \
        CHECK_CALL(Type, call_##Name##_list(env, receiver, method, ARGUMENTS), \
                   virtual_matches, "Call" #Name "MethodV"); \
        CHECK_CALL(Type, \
                   (*env)->CallNonvirtual##Name##Method(env, receiver, base, method, ARGUMENTS), \
                   matches, "CallNonvirtual" #Name "Method"); \
        CHECK_CALL(Type, nonvirtual_##Name##_list(env, receiver, base, method, ARGUMENTS), \
                   matches, "CallNonvirtual" #Name "MethodV"); \
        CHECK_CALL(Type, (*env)->CallStatic##Name##Method(env, base, static_method, ARGUMENTS), \
                   matches, "CallStatic" #Name "Method"); \
        CHECK_CALL(Type, static_##Name##_list(env, base, static_method, ARGUMENTS), \
                   matches, "CallStatic" #Name "MethodV"); \
    } while (0)

jboolean variadic_demo_verify(JNIEnv *env, jobject receiver, jclass base) {
    CHECK_CALLS(Object, jobject, "Ljava/lang/Object;",
                (*env)->IsSameObject(env, result, receiver),
                (*env)->IsSameObject(env, result, receiver));
    CHECK_CALLS(Boolean, jboolean, "Z", result == JNI_TRUE, result == JNI_TRUE);
    CHECK_CALLS(Byte, jbyte, "B", result == -101, result == -101);
    CHECK_CALLS(Char, jchar, "C", result == 0xabcd, result == 0xabcd);
    CHECK_CALLS(Short, jshort, "S", result == -23456, result == -23456);
    // Child overrides valueInt
    CHECK_CALLS(Int, jint, "I", result == 654321, result == 123456);
    CHECK_CALLS(Long, jlong, "J",
                result == 0x1122334455667788LL, result == 0x1122334455667788LL);
    CHECK_CALLS(Float, jfloat, "F", result == 1.25f, result == 1.25f);
    CHECK_CALLS(Double, jdouble, "D", result == -2.5, result == -2.5);

    // a void method counts its calls instead
    jmethodID method = (*env)->GetMethodID(env, base, "valueVoid", SIGNATURE "V");
    jmethodID static_method = (*env)->GetStaticMethodID(env, base, "staticVoid", SIGNATURE "V");
    jfieldID void_calls = (*env)->GetStaticFieldID(env, base, "voidCalls", "I");
    CHECK(method && static_method && void_calls, "IDs of valueVoid, staticVoid and voidCalls");
    CHECK_VOID_CALL((*env)->CallVoidMethod(env, receiver, method, ARGUMENTS), "CallVoidMethod");
    CHECK_VOID_CALL(call_Void_list(env, receiver, method, ARGUMENTS), "CallVoidMethodV");
    CHECK_VOID_CALL((*env)->CallNonvirtualVoidMethod(env, receiver, base, method, ARGUMENTS),
                    "CallNonvirtualVoidMethod");
    CHECK_VOID_CALL(nonvirtual_Void_list(env, receiver, base, method, ARGUMENTS),
                    "CallNonvirtualVoidMethodV");
    CHECK_VOID_CALL((*env)->CallStaticVoidMethod(env, base, static_method, ARGUMENTS),
                    "CallStaticVoidMethod");
    CHECK_VOID_CALL(static_Void_list(env, base, static_method, ARGUMENTS),
                    "CallStaticVoidMethodV");
    CHECK((*env)->GetStaticIntField(env, base, void_calls) == 6, "calls of the void methods");

    method = (*env)->GetMethodID(env, base, "valueInt", SIGNATURE "I");
    CHECK(method, "method ID of valueInt");
    CHECK_CALL(jboolean, call_twice_with_one_list(env, receiver, method, ARGUMENTS), result,
               "CallIntMethodV twice with one va_list");

    jmethodID constructor = (*env)->GetMethodID(env, base, "<init>", SIGNATURE "V");
    jfieldID marker = (*env)->GetFieldID(env, base, "marker", "I");
    CHECK(constructor && marker, "IDs of the constructor and marker");
    CHECK_CALL(jobject, (*env)->NewObject(env, base, constructor, ARGUMENTS),
               result && (*env)->GetIntField(env, result, marker) == 42, "NewObject");
    CHECK_CALL(jobject, new_object_list(env, base, constructor, ARGUMENTS),
               result && (*env)->GetIntField(env, result, marker) == 42, "NewObjectV");

    // without arguments there is nothing to read
    method = (*env)->GetMethodID(env, base, "zero", "()I");
    static_method = (*env)->GetStaticMethodID(env, base, "staticZero", "()I");
    CHECK(method && static_method, "method IDs of zero and staticZero");
    CHECK_CALL(jint, (*env)->CallIntMethod(env, receiver, method), result == 11,
               "CallIntMethod without arguments");
    CHECK_CALL(jint, call_Int_list(env, receiver, method), result == 11,
               "CallIntMethodV without arguments");
    CHECK_CALL(jint, (*env)->CallNonvirtualIntMethod(env, receiver, base, method), result == 9,
               "CallNonvirtualIntMethod without arguments");
    CHECK_CALL(jint, nonvirtual_Int_list(env, receiver, base, method), result == 9,
               "CallNonvirtualIntMethodV without arguments");
    CHECK_CALL(jint, (*env)->CallStaticIntMethod(env, base, static_method), result == 10,
               "CallStaticIntMethod without arguments");
    CHECK_CALL(jint, static_Int_list(env, base, static_method), result == 10,
               "CallStaticIntMethodV without arguments");

    method = (*env)->GetMethodID(env, base, "throwing", "()I");
    static_method = (*env)->GetStaticMethodID(env, base, "staticThrowing", "()I");
    constructor = (*env)->GetMethodID(env, base, "<init>", "(I)V");
    CHECK(method && static_method && constructor,
          "IDs of throwing, staticThrowing and the constructor taking an int");
    CHECK_THROWS(jint, (*env)->CallIntMethod(env, receiver, method),
                 "CallIntMethod of a method that throws");
    CHECK_THROWS(jint, call_Int_list(env, receiver, method),
                 "CallIntMethodV of a method that throws");
    CHECK_THROWS(jint, (*env)->CallNonvirtualIntMethod(env, receiver, base, method),
                 "CallNonvirtualIntMethod of a method that throws");
    CHECK_THROWS(jint, nonvirtual_Int_list(env, receiver, base, method),
                 "CallNonvirtualIntMethodV of a method that throws");
    CHECK_THROWS(jint, (*env)->CallStaticIntMethod(env, base, static_method),
                 "CallStaticIntMethod of a method that throws");
    CHECK_THROWS(jint, static_Int_list(env, base, static_method),
                 "CallStaticIntMethodV of a method that throws");
    CHECK_THROWS(jobject, (*env)->NewObject(env, base, constructor, -1),
                 "NewObject of a constructor that throws");
    CHECK_THROWS(jobject, new_object_list(env, base, constructor, -1),
                 "NewObjectV of a constructor that throws");

    // nothing overrides a private method, so a virtual call runs it, not Child.secret
    method = (*env)->GetMethodID(env, base, "secret", "()I");
    CHECK(method, "method ID of secret");
    CHECK_CALL(jint, (*env)->CallIntMethod(env, receiver, method), result == 1,
               "CallIntMethod of a private method");
    CHECK_CALL(jint, call_Int_list(env, receiver, method), result == 1,
               "CallIntMethodV of a private method");

    // a nonvirtual call runs the method of the ID, one Child inherits too, whatever the class
    jclass child = (*env)->GetObjectClass(env, receiver);
    CHECK(child, "class of the receiver");
    method = (*env)->GetMethodID(env, child, "valueByte", SIGNATURE "B");
    CHECK(method, "method ID of valueByte of Child");
    CHECK_CALL(jbyte, (*env)->CallNonvirtualByteMethod(env, receiver, child, method, ARGUMENTS),
               result == -101, "CallNonvirtualByteMethod of an inherited method");
    CHECK_CALL(jbyte, nonvirtual_Byte_list(env, receiver, child, method, ARGUMENTS),
               result == -101, "CallNonvirtualByteMethodV of an inherited method");
    method = (*env)->GetMethodID(env, base, "zero", "()I");
    CHECK(method, "method ID of zero");
    CHECK_CALL(jint, (*env)->CallNonvirtualIntMethod(env, receiver, child, method), result == 9,
               "CallNonvirtualIntMethod with the class of an override");
    CHECK_CALL(jint, nonvirtual_Int_list(env, receiver, child, method), result == 9,
               "CallNonvirtualIntMethodV with the class of an override");

    CHECK_THROWS_NULL_POINTER(jint, (*env)->CallIntMethod(env, NULL, method),
                              "CallIntMethod on null");
    CHECK_THROWS_NULL_POINTER(jint, call_Int_list(env, NULL, method), "CallIntMethodV on null");
    CHECK_THROWS_NULL_POINTER(jint, (*env)->CallNonvirtualIntMethod(env, NULL, base, method),
                              "CallNonvirtualIntMethod on null");
    CHECK_THROWS_NULL_POINTER(jint, nonvirtual_Int_list(env, NULL, base, method),
                              "CallNonvirtualIntMethodV on null");

    // a result narrower than an int comes widened, as a Java int, to CallIntMethod
    method = (*env)->GetMethodID(env, base, "valueShort", SIGNATURE "S");
    CHECK(method, "method ID of valueShort");
    CHECK_CALL(jint, (*env)->CallIntMethod(env, receiver, method, ARGUMENTS), result == -23456,
               "CallIntMethod of a short method");
    CHECK_CALL(jint, call_Int_list(env, receiver, method, ARGUMENTS), result == -23456,
               "CallIntMethodV of a short method");
    method = (*env)->GetMethodID(env, base, "valueByte", SIGNATURE "B");
    CHECK(method, "method ID of valueByte");
    CHECK_CALL(jint, (*env)->CallIntMethod(env, receiver, method, ARGUMENTS), result == -101,
               "CallIntMethod of a byte method");
    method = (*env)->GetMethodID(env, base, "valueChar", SIGNATURE "C");
    CHECK(method, "method ID of valueChar");
    CHECK_CALL(jint, (*env)->CallIntMethod(env, receiver, method, ARGUMENTS), result == 0xabcd,
               "CallIntMethod of a char method");
    method = (*env)->GetMethodID(env, base, "valueBoolean", SIGNATURE "Z");
    CHECK(method, "method ID of valueBoolean");
    CHECK_CALL(jint, (*env)->CallIntMethod(env, receiver, method, ARGUMENTS), result == 1,
               "CallIntMethod of a boolean method");

    return JNI_TRUE;
}

// Passes an int where `isTrue` takes a boolean, which is what a C caller's boolean has become
// by the time it is passed.
jboolean variadic_demo_as_boolean(JNIEnv *env, jclass base, jint value, jboolean as_list) {
    jmethodID method = (*env)->GetStaticMethodID(env, base, "isTrue", "(Z)Z");
    if (!method) {
        return JNI_FALSE;
    }
    jboolean result = as_list ? static_Boolean_list(env, base, method, value)
                              : (*env)->CallStaticBooleanMethod(env, base, method, value);
    return result != JNI_FALSE;
}

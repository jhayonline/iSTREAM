import { ActivityIndicator, Pressable, Text, View } from "react-native";

import { colors, radius, space } from "@/theme";

export function Loading({ label }: { label: string }) {
  return (
    <View style={{ alignItems: "center", gap: space.md, paddingVertical: space.xxl }}>
      <ActivityIndicator color={colors.accent} />
      <Text style={{ color: colors.dim, fontSize: 14 }}>{label}</Text>
    </View>
  );
}

export function Notice({
  title,
  detail,
  action,
  onAction,
}: {
  title: string;
  detail?: string;
  action?: string;
  onAction?: () => void;
}) {
  return (
    <View style={{ alignItems: "center", gap: space.sm, paddingVertical: space.xxl, paddingHorizontal: space.xl }}>
      <Text style={{ color: colors.fg, fontSize: 17, fontWeight: "700", textAlign: "center" }}>{title}</Text>
      {detail ? (
        <Text selectable style={{ color: colors.dim, fontSize: 14, lineHeight: 20, textAlign: "center" }}>
          {detail}
        </Text>
      ) : null}
      {action && onAction ? <Button label={action} onPress={onAction} style={{ marginTop: space.sm }} /> : null}
    </View>
  );
}

export function Button({
  label,
  onPress,
  quiet,
  disabled,
  style,
}: {
  label: string;
  onPress: () => void;
  quiet?: boolean;
  disabled?: boolean;
  style?: object;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        {
          minHeight: 48,
          paddingHorizontal: space.xl,
          borderRadius: radius.pill,
          alignItems: "center",
          justifyContent: "center",
          backgroundColor: quiet ? colors.raised : colors.accent,
          borderWidth: quiet ? 1 : 0,
          borderColor: colors.line,
          opacity: disabled ? 0.45 : pressed ? 0.8 : 1,
        },
        style,
      ]}
    >
      <Text style={{ color: quiet ? colors.fg : colors.ink, fontSize: 16, fontWeight: "700" }}>{label}</Text>
    </Pressable>
  );
}

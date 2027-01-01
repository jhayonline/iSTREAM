import { Image } from "expo-image";
import { LinearGradient } from "expo-linear-gradient";
import { Play } from "lucide-react-native";
import { useState } from "react";
import { FlatList, Pressable, Text, useWindowDimensions, View } from "react-native";

import { openTitle } from "@/components/poster";
import type { Title } from "@/lib/api";
import { colors, radius, space } from "@/theme";

/** The featured titles at the top of Home: swipe sideways to move between them. */
export function Hero({ titles, topInset }: { titles: Title[]; topInset: number }) {
  const { width, height } = useWindowDimensions();
  const [index, setIndex] = useState(0);
  const tall = Math.min(Math.round(width * 1.15), Math.round(height * 0.62));

  return (
    <View>
      <FlatList
        horizontal
        pagingEnabled
        data={titles}
        keyExtractor={(item, index) => `${item.id}-${index}`}
        showsHorizontalScrollIndicator={false}
        onMomentumScrollEnd={(event) => setIndex(Math.round(event.nativeEvent.contentOffset.x / width))}
        getItemLayout={(_, i) => ({ length: width, offset: width * i, index: i })}
        initialNumToRender={1}
        windowSize={3}
        renderItem={({ item }) => (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={`Watch ${item.title}`}
            onPress={() => openTitle(item)}
            style={{ width, height: tall, backgroundColor: colors.panel }}
          >
            <Image source={item.backdrop} style={{ flex: 1 }} contentFit="cover" transition={200} />
            <LinearGradient
              colors={["rgba(13,11,18,0.55)", "rgba(13,11,18,0)", "rgba(13,11,18,0.75)", colors.ink]}
              locations={[0, 0.28, 0.72, 1]}
              style={{ position: "absolute", top: 0, right: 0, bottom: 0, left: 0 }}
            />
            <View
              style={{
                position: "absolute",
                left: space.lg,
                right: space.lg,
                bottom: space.xl,
                gap: space.sm,
              }}
            >
              <Text style={{ color: colors.fg, fontSize: 30, lineHeight: 34, fontWeight: "800" }} numberOfLines={2}>
                {item.title}
              </Text>
              <Text style={{ color: colors.dim, fontSize: 14 }} numberOfLines={1}>
                {[item.year, item.series ? "Series" : "Film", item.rating ? `${item.rating} rating` : ""]
                  .filter(Boolean)
                  .join("   ")}
              </Text>
              <View
                style={{
                  alignSelf: "flex-start",
                  flexDirection: "row",
                  alignItems: "center",
                  gap: space.sm,
                  marginTop: space.xs,
                  height: 46,
                  paddingHorizontal: space.xl,
                  borderRadius: radius.pill,
                  backgroundColor: colors.accent,
                }}
              >
                <Play size={16} color={colors.ink} fill={colors.ink} />
                <Text style={{ color: colors.ink, fontSize: 16, fontWeight: "700" }}>Watch</Text>
              </View>
            </View>
          </Pressable>
        )}
      />
      <Text
        style={{
          position: "absolute",
          top: topInset + space.sm,
          left: space.lg,
          color: colors.fg,
          fontSize: 22,
          fontWeight: "900",
          letterSpacing: -0.5,
        }}
      >
        iSTREAM
      </Text>
      <View style={{ flexDirection: "row", justifyContent: "center", gap: 6, paddingTop: space.xs }}>
        {titles.map((item, i) => (
          <View
            key={`${item.id}-${i}`}
            style={{
              width: i === index ? 18 : 6,
              height: 6,
              borderRadius: 3,
              backgroundColor: i === index ? colors.accent : colors.line,
            }}
          />
        ))}
      </View>
    </View>
  );
}

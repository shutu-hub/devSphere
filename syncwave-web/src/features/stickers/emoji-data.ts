/**
 * Small, build-time Unicode emoji set for the M1 picker.
 *
 * The characters are Unicode code points; names and Chinese search keywords are
 * maintained in this repository. No CDN, remote dataset, or runtime network
 * request is used. This is intentionally a common-use subset (not a naming /
 * shortcode registry), and no image assets or third-party emoji fonts ship with
 * it.
 */
export type EmojiEntry = {
  value: string;
  name: string;
  keywords: readonly string[];
};

export type EmojiCategory = {
  id: string;
  label: string;
  entries: readonly EmojiEntry[];
};

const smile: EmojiEntry[] = [
  { value: '😀', name: '咧嘴笑', keywords: ['笑', '开心', '高兴'] },
  { value: '😃', name: '大笑', keywords: ['笑', '开心'] },
  { value: '😄', name: '眯眼笑', keywords: ['笑', '开心'] },
  { value: '😁', name: '露齿笑', keywords: ['笑', '开心'] },
  { value: '😆', name: '大笑', keywords: ['笑', '开心', '眯眼'] },
  { value: '😅', name: '苦笑', keywords: ['笑', '尴尬', '汗'] },
  { value: '😂', name: '笑哭', keywords: ['笑', '眼泪', '开心'] },
  { value: '🤣', name: '笑倒', keywords: ['笑', '眼泪', '开心'] },
  { value: '😊', name: '微笑', keywords: ['笑', '开心', '害羞'] },
  { value: '😇', name: '天使微笑', keywords: ['笑', '天使', '善良'] },
  { value: '🙂', name: '微笑', keywords: ['笑', '平静'] },
  { value: '😉', name: '眨眼', keywords: ['笑', '眨眼'] },
  { value: '😍', name: '花痴', keywords: ['喜欢', '爱', '眼睛'] },
  { value: '🥰', name: '喜爱', keywords: ['爱', '喜欢', '心'] },
  { value: '😘', name: '飞吻', keywords: ['爱', '亲亲', '吻'] },
  { value: '😋', name: '好吃', keywords: ['好吃', '馋', '笑'] },
  { value: '😎', name: '墨镜', keywords: ['酷', '墨镜', '自信'] },
  { value: '🤩', name: '星星眼', keywords: ['惊喜', '喜欢', '星星'] },
  { value: '🥳', name: '庆祝', keywords: ['庆祝', '开心', '派对'] },
  { value: '🤔', name: '思考', keywords: ['想', '疑问', '思考'] },
  { value: '🤭', name: '偷笑', keywords: ['笑', '害羞'] },
  { value: '🤫', name: '嘘', keywords: ['安静', '秘密'] },
  { value: '😐', name: '无语', keywords: ['无语', '平静'] },
  { value: '🙄', name: '翻白眼', keywords: ['无语', '白眼'] },
  { value: '😏', name: '得意', keywords: ['得意', '笑'] },
  { value: '😢', name: '哭泣', keywords: ['哭', '难过', '眼泪'] },
  { value: '😭', name: '大哭', keywords: ['哭', '难过', '眼泪'] },
  { value: '🥺', name: '恳求', keywords: ['可怜', '委屈', '请求'] },
  { value: '😡', name: '愤怒', keywords: ['生气', '愤怒'] },
  { value: '😱', name: '惊恐', keywords: ['害怕', '惊恐'] },
  { value: '😴', name: '睡觉', keywords: ['困', '睡觉'] },
  { value: '🤯', name: '爆炸头', keywords: ['震惊', '爆炸'] },
  { value: '😳', name: '脸红', keywords: ['害羞', '脸红'] },
  { value: '🥳', name: '庆祝', keywords: ['庆祝', '开心', '派对'] },
  { value: '😇', name: '天使', keywords: ['善良', '天使'] },
  { value: '🤗', name: '拥抱', keywords: ['拥抱', '开心'] },
  { value: '🤐', name: '闭嘴', keywords: ['闭嘴', '秘密'] },
  { value: '😬', name: '尴尬', keywords: ['尴尬', '咧嘴'] },
];

const gesture: EmojiEntry[] = [
  { value: '👍', name: '点赞', keywords: ['好', '赞', '同意'] },
  { value: '👎', name: '点踩', keywords: ['不好', '踩'] },
  { value: '👌', name: '好的', keywords: ['好', '可以', 'ok'] },
  { value: '✌️', name: '胜利', keywords: ['胜利', '耶'] },
  { value: '🤞', name: '祝好运', keywords: ['好运', '祈祷'] },
  { value: '🤙', name: '打电话', keywords: ['电话', '联系'] },
  { value: '👏', name: '鼓掌', keywords: ['鼓掌', '欢迎', '赞'] },
  { value: '🙌', name: '举手庆祝', keywords: ['庆祝', '举手'] },
  { value: '🙏', name: '感谢', keywords: ['谢谢', '拜托', '祈祷'] },
  { value: '💪', name: '加油', keywords: ['加油', '力量', '手臂'] },
  { value: '👋', name: '挥手', keywords: ['你好', '再见', '挥手'] },
  { value: '🤝', name: '握手', keywords: ['合作', '握手', '同意'] },
  { value: '👈', name: '向左', keywords: ['左', '箭头', '手势'] },
  { value: '👉', name: '向右', keywords: ['右', '箭头', '手势'] },
  { value: '👆', name: '向上', keywords: ['上', '箭头', '手势'] },
  { value: '👇', name: '向下', keywords: ['下', '箭头', '手势'] },
  { value: '✋', name: '举手', keywords: ['举手', '停下'] },
  { value: '🖖', name: '瓦肯举手礼', keywords: ['星际', '手势'] },
  { value: '👌', name: 'OK', keywords: ['好', 'ok'] },
];

const heart: EmojiEntry[] = [
  { value: '❤️', name: '红心', keywords: ['爱', '心', '喜欢'] },
  { value: '🧡', name: '橙心', keywords: ['爱', '心'] },
  { value: '💛', name: '黄心', keywords: ['爱', '心'] },
  { value: '💚', name: '绿心', keywords: ['爱', '心'] },
  { value: '💙', name: '蓝心', keywords: ['爱', '心'] },
  { value: '💜', name: '紫心', keywords: ['爱', '心'] },
  { value: '🖤', name: '黑心', keywords: ['心', '黑'] },
  { value: '🤍', name: '白心', keywords: ['心', '白'] },
  { value: '🤎', name: '棕心', keywords: ['心', '棕'] },
  { value: '💔', name: '心碎', keywords: ['难过', '心碎', '失恋'] },
  { value: '💕', name: '两颗心', keywords: ['爱', '心', '喜欢'] },
  { value: '💖', name: '闪亮的心', keywords: ['爱', '心', '闪亮'] },
  { value: '💗', name: '成长的心', keywords: ['爱', '心'] },
  { value: '💓', name: '心跳', keywords: ['心', '喜欢', '心跳'] },
  { value: '💘', name: '一箭穿心', keywords: ['爱', '心', '丘比特'] },
  { value: '💝', name: '心形礼物', keywords: ['爱', '心', '礼物'] },
  { value: '💞', name: '旋转的心', keywords: ['爱', '心'] },
];

const animal: EmojiEntry[] = [
  { value: '🐶', name: '狗', keywords: ['狗', '小狗', '宠物'] },
  { value: '🐱', name: '猫', keywords: ['猫', '小猫', '宠物'] },
  { value: '🐭', name: '老鼠', keywords: ['鼠', '老鼠'] },
  { value: '🐹', name: '仓鼠', keywords: ['仓鼠', '宠物'] },
  { value: '🐰', name: '兔子', keywords: ['兔', '兔子'] },
  { value: '🦊', name: '狐狸', keywords: ['狐狸'] },
  { value: '🐻', name: '熊', keywords: ['熊'] },
  { value: '🐼', name: '熊猫', keywords: ['熊猫'] },
  { value: '🐨', name: '考拉', keywords: ['考拉'] },
  { value: '🐯', name: '老虎', keywords: ['虎', '老虎'] },
  { value: '🦁', name: '狮子', keywords: ['狮子'] },
  { value: '🐮', name: '奶牛', keywords: ['牛', '奶牛'] },
  { value: '🐷', name: '猪', keywords: ['猪'] },
  { value: '🐸', name: '青蛙', keywords: ['青蛙', '蛙'] },
  { value: '🐵', name: '猴子', keywords: ['猴', '猴子'] },
  { value: '🐔', name: '鸡', keywords: ['鸡'] },
  { value: '🐧', name: '企鹅', keywords: ['企鹅'] },
  { value: '🐦', name: '鸟', keywords: ['鸟'] },
  { value: '🦄', name: '独角兽', keywords: ['独角兽', '马'] },
  { value: '🐝', name: '蜜蜂', keywords: ['蜜蜂', '蜂'] },
  { value: '🦋', name: '蝴蝶', keywords: ['蝴蝶'] },
  { value: '🐢', name: '乌龟', keywords: ['乌龟', '龟'] },
  { value: '🐙', name: '章鱼', keywords: ['章鱼'] },
  { value: '🐬', name: '海豚', keywords: ['海豚'] },
  { value: '🐳', name: '鲸鱼', keywords: ['鲸鱼', '海'] },
  { value: '🐟', name: '鱼', keywords: ['鱼'] },
];

const food: EmojiEntry[] = [
  { value: '🍎', name: '苹果', keywords: ['苹果', '水果'] },
  { value: '🍊', name: '橘子', keywords: ['橘子', '水果'] },
  { value: '🍋', name: '柠檬', keywords: ['柠檬', '水果'] },
  { value: '🍌', name: '香蕉', keywords: ['香蕉', '水果'] },
  { value: '🍉', name: '西瓜', keywords: ['西瓜', '水果'] },
  { value: '🍇', name: '葡萄', keywords: ['葡萄', '水果'] },
  { value: '🍓', name: '草莓', keywords: ['草莓', '水果'] },
  { value: '🍒', name: '樱桃', keywords: ['樱桃', '水果'] },
  { value: '🍑', name: '桃子', keywords: ['桃子', '水果'] },
  { value: '🍍', name: '菠萝', keywords: ['菠萝', '水果'] },
  { value: '🥥', name: '椰子', keywords: ['椰子', '水果'] },
  { value: '🥝', name: '猕猴桃', keywords: ['猕猴桃', '水果'] },
  { value: '🍅', name: '西红柿', keywords: ['西红柿', '番茄'] },
  { value: '🥑', name: '牛油果', keywords: ['牛油果', '鳄梨'] },
  { value: '🥕', name: '胡萝卜', keywords: ['胡萝卜', '蔬菜'] },
  { value: '🌽', name: '玉米', keywords: ['玉米'] },
  { value: '🍞', name: '面包', keywords: ['面包', '早餐'] },
  { value: '🧀', name: '奶酪', keywords: ['奶酪', '芝士'] },
  { value: '🥚', name: '鸡蛋', keywords: ['鸡蛋', '蛋'] },
  { value: '🍔', name: '汉堡', keywords: ['汉堡', '快餐'] },
  { value: '🍟', name: '薯条', keywords: ['薯条', '快餐'] },
  { value: '🍕', name: '披萨', keywords: ['披萨', '比萨'] },
  { value: '🍜', name: '面条', keywords: ['面', '面条', '拉面'] },
  { value: '🍚', name: '米饭', keywords: ['米饭', '饭'] },
  { value: '🍣', name: '寿司', keywords: ['寿司'] },
  { value: '🍰', name: '蛋糕', keywords: ['蛋糕', '甜点'] },
  { value: '🍪', name: '饼干', keywords: ['饼干', '甜点'] },
  { value: '🍫', name: '巧克力', keywords: ['巧克力', '甜点'] },
  { value: '🍭', name: '棒棒糖', keywords: ['糖', '甜'] },
  { value: '☕', name: '咖啡', keywords: ['咖啡', '饮料'] },
  { value: '🍵', name: '茶', keywords: ['茶', '饮料'] },
  { value: '🍺', name: '啤酒', keywords: ['啤酒', '饮料'] },
  { value: '🥤', name: '饮料', keywords: ['饮料', '汽水'] },
];

const activity: EmojiEntry[] = [
  { value: '⚽', name: '足球', keywords: ['足球', '运动'] },
  { value: '🏀', name: '篮球', keywords: ['篮球', '运动'] },
  { value: '🏈', name: '橄榄球', keywords: ['橄榄球', '运动'] },
  { value: '⚾', name: '棒球', keywords: ['棒球', '运动'] },
  { value: '🎾', name: '网球', keywords: ['网球', '运动'] },
  { value: '🏓', name: '乒乓球', keywords: ['乒乓球', '运动'] },
  { value: '🏸', name: '羽毛球', keywords: ['羽毛球', '运动'] },
  { value: '🎯', name: '靶心', keywords: ['目标', '命中'] },
  { value: '🎮', name: '游戏', keywords: ['游戏', '手柄'] },
  { value: '🎲', name: '骰子', keywords: ['骰子', '游戏'] },
  { value: '🎨', name: '调色板', keywords: ['画画', '艺术'] },
  { value: '🎬', name: '场记板', keywords: ['电影', '拍摄'] },
  { value: '🎤', name: '麦克风', keywords: ['唱歌', '麦克风'] },
  { value: '🎧', name: '耳机', keywords: ['音乐', '耳机'] },
  { value: '🎸', name: '吉他', keywords: ['音乐', '吉他'] },
  { value: '🎹', name: '钢琴', keywords: ['音乐', '钢琴'] },
  { value: '🏆', name: '奖杯', keywords: ['奖杯', '胜利'] },
  { value: '🏅', name: '奖牌', keywords: ['奖牌', '成绩'] },
  { value: '🎉', name: '庆祝', keywords: ['庆祝', '派对', '彩带'] },
  { value: '🎁', name: '礼物', keywords: ['礼物', '惊喜'] },
];

const travel: EmojiEntry[] = [
  { value: '🚗', name: '汽车', keywords: ['汽车', '车', '出行'] },
  { value: '🚕', name: '出租车', keywords: ['出租车', '车'] },
  { value: '🚌', name: '公交车', keywords: ['公交', '巴士', '车'] },
  { value: '🚲', name: '自行车', keywords: ['自行车', '单车'] },
  { value: '🛵', name: '电动车', keywords: ['电动车', '摩托车'] },
  { value: '✈️', name: '飞机', keywords: ['飞机', '旅行'] },
  { value: '🚀', name: '火箭', keywords: ['火箭', '起飞'] },
  { value: '🚁', name: '直升机', keywords: ['直升机'] },
  { value: '⛵', name: '帆船', keywords: ['帆船', '海'] },
  { value: '🚢', name: '轮船', keywords: ['轮船', '船'] },
  { value: '🏠', name: '房子', keywords: ['房子', '家'] },
  { value: '🏢', name: '办公楼', keywords: ['办公楼', '工作'] },
  { value: '🏫', name: '学校', keywords: ['学校', '学习'] },
  { value: '🏥', name: '医院', keywords: ['医院', '生病'] },
  { value: '🏦', name: '银行', keywords: ['银行', '钱'] },
  { value: '⛰️', name: '山', keywords: ['山', '旅行'] },
  { value: '🏖️', name: '海滩', keywords: ['海滩', '度假'] },
  { value: '🌙', name: '月亮', keywords: ['月亮', '夜晚'] },
  { value: '☀️', name: '太阳', keywords: ['太阳', '晴天'] },
  { value: '☁️', name: '云', keywords: ['云', '天气'] },
  { value: '🌈', name: '彩虹', keywords: ['彩虹', '天气'] },
];

const object: EmojiEntry[] = [
  { value: '📱', name: '手机', keywords: ['手机', '电话'] },
  { value: '💻', name: '笔记本电脑', keywords: ['电脑', '笔记本'] },
  { value: '⌚', name: '手表', keywords: ['手表', '时间'] },
  { value: '📷', name: '相机', keywords: ['相机', '照片'] },
  { value: '📺', name: '电视', keywords: ['电视'] },
  { value: '📚', name: '书本', keywords: ['书', '阅读'] },
  { value: '✏️', name: '铅笔', keywords: ['铅笔', '写'] },
  { value: '📝', name: '备忘录', keywords: ['笔记', '记录'] },
  { value: '🔒', name: '锁', keywords: ['锁', '安全'] },
  { value: '🔑', name: '钥匙', keywords: ['钥匙', '密码'] },
  { value: '🔨', name: '锤子', keywords: ['锤子', '工具'] },
  { value: '🛠️', name: '工具', keywords: ['工具', '维修'] },
  { value: '📦', name: '箱子', keywords: ['箱子', '包裹'] },
  { value: '💰', name: '钱袋', keywords: ['钱', '财富'] },
  { value: '💎', name: '钻石', keywords: ['钻石', '宝石'] },
  { value: '💡', name: '灯泡', keywords: ['想法', '灯泡'] },
  { value: '🔦', name: '手电筒', keywords: ['手电筒', '光'] },
  { value: '⏰', name: '闹钟', keywords: ['闹钟', '时间'] },
  { value: '🧧', name: '红包', keywords: ['红包', '礼物'] },
  { value: '🎈', name: '气球', keywords: ['气球', '庆祝'] },
];

const symbol: EmojiEntry[] = [
  { value: '✅', name: '勾', keywords: ['完成', '正确', '对'] },
  { value: '❌', name: '叉', keywords: ['错误', '不行', '错'] },
  { value: '⚠️', name: '警告', keywords: ['警告', '注意'] },
  { value: '❓', name: '问号', keywords: ['问', '疑问'] },
  { value: '❗', name: '感叹号', keywords: ['重要', '感叹'] },
  { value: '💯', name: '一百分', keywords: ['满分', '100'] },
  { value: '✨', name: '闪亮', keywords: ['闪亮', '星星'] },
  { value: '🔥', name: '火', keywords: ['火', '热门'] },
  { value: '⭐', name: '星星', keywords: ['星星', '收藏'] },
  { value: '👑', name: '皇冠', keywords: ['皇冠', '冠军'] },
  { value: '💤', name: '睡眠', keywords: ['困', '睡觉'] },
  { value: '💬', name: '消息', keywords: ['消息', '聊天'] },
  { value: '🔔', name: '铃铛', keywords: ['提醒', '通知'] },
  { value: '🎵', name: '音符', keywords: ['音乐', '音符'] },
];

export const EMOJI_CATEGORIES: readonly EmojiCategory[] = [
  { id: 'smile', label: '笑脸', entries: smile },
  { id: 'gesture', label: '手势', entries: gesture },
  { id: 'heart', label: '心形', entries: heart },
  { id: 'animal', label: '动物', entries: animal },
  { id: 'food', label: '食物', entries: food },
  { id: 'activity', label: '活动', entries: activity },
  { id: 'travel', label: '旅行', entries: travel },
  { id: 'object', label: '物品', entries: object },
  { id: 'symbol', label: '符号', entries: symbol },
];

export const EMOJI_SEARCH_LIMIT = 120;

export function searchEmoji(query: string): EmojiEntry[] {
  const raw = query.trim().toLowerCase();
  const found: EmojiEntry[] = [];
  const seen = new Set<string>();
  for (const category of EMOJI_CATEGORIES) {
    for (const entry of category.entries) {
      if (seen.has(entry.value)) continue;
      if (!raw || entry.value.includes(raw) || entry.name.toLowerCase().includes(raw) ||
          category.label.toLowerCase().includes(raw) ||
          entry.keywords.some(keyword => keyword.toLowerCase().includes(raw))) {
        found.push(entry);
        seen.add(entry.value);
        if (found.length >= EMOJI_SEARCH_LIMIT) return found;
      }
    }
  }
  return found;
}

export function emojiCount(): number {
  return new Set(EMOJI_CATEGORIES.flatMap(category => category.entries.map(entry => entry.value))).size;
}

export function emojiName(value: string): string {
  for (const category of EMOJI_CATEGORIES) {
    const entry = category.entries.find(item => item.value === value);
    if (entry) return entry.name;
  }
  return value;
}
